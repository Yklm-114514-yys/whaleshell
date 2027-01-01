//! 首次启动同意标记 data\agreement_accepted 的读写规则。

use sha2::{Digest, Sha256};

pub const FILE_NAME: &str = "agreement_accepted";
pub const HASH_KEY: &str = "terms_sha256=";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentMarkerState {
    Missing,
    LegacyAccepted,
    Accepted,
    Outdated,
}

pub fn compute_terms_hash(terms: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(terms) {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

// 第一行 yyyy-MM-dd HH:mm:ss，第二行 terms_sha256=<hash>，以 \n 结尾
pub fn format_marker(accepted_at: &str, terms_hash: &str) -> String {
    format!("{accepted_at}\n{HASH_KEY}{terms_hash}\n")
}

// 纯文本判断：空白 -> Missing；有 HashKey 行且值等于 current_terms_hash（忽略大小写）-> Accepted；
// 有 HashKey 行但不相等 -> Outdated；没有任何 HashKey 行但非空 -> LegacyAccepted（旧版仅时间戳，迁移用）
pub fn evaluate(content: Option<&str>, current_terms_hash: &str) -> ConsentMarkerState {
    use ConsentMarkerState::*;
    let Some(content) = content else { return Missing };
    if content.trim().is_empty() {
        return Missing;
    }

    let mut has_hash = false;
    for raw in content.split('\n') {
        let line = raw.trim_end_matches('\r');
        let is_hash_line = line
            .get(..HASH_KEY.len())
            .is_some_and(|key| key.eq_ignore_ascii_case(HASH_KEY));
        if !is_hash_line {
            continue;
        }
        has_hash = true;
        if line[HASH_KEY.len()..].trim().eq_ignore_ascii_case(current_terms_hash) {
            return Accepted;
        }
    }
    if has_hash { Outdated } else { LegacyAccepted }
}

// 旧标记第一行若是合法的 yyyy-MM-dd HH:mm:ss 则原样返回，否则 None（调用方改用当前时间）
pub fn extract_accepted_at(content: Option<&str>) -> Option<&str> {
    let content = content?;
    if content.trim().is_empty() {
        return None;
    }
    let first = content.split('\n').next()?.trim_end_matches('\r');
    valid_timestamp(first)?;
    Some(first)
}

// 与 DateTime.TryParseExact("yyyy-MM-dd HH:mm:ss") 等价：定长、全数字、日历范围内
fn valid_timestamp(text: &str) -> Option<()> {
    let b = text.as_bytes();
    if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let digits = |from: usize, to: usize| -> Option<u32> {
        let part = &b[from..to];
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    let (year, month, day, hour, minute, second) =
        (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?, digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    (year >= 1
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days[(month - 1) as usize]
        && hour < 24
        && minute < 60
        && second < 60)
        .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY_BYTES_HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const CURRENT_HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const ACCEPTED_AT: &str = "2026-01-02 03:04:05";

    #[test]
    fn compute_terms_hash_empty_bytes_returns_known_sha256() {
        assert_eq!(EMPTY_BYTES_HASH, compute_terms_hash(&[]));
    }

    #[test]
    fn compute_terms_hash_returns_lowercase_sha256_hex() {
        let hash = compute_terms_hash(b"WhaleShell");
        assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{hash}");
    }

    #[test]
    fn evaluate_missing_content_returns_missing() {
        for content in [None, Some(""), Some(" \t\r\n")] {
            assert_eq!(ConsentMarkerState::Missing, evaluate(content, CURRENT_HASH));
        }
    }

    #[test]
    fn evaluate_legacy_timestamp_returns_legacy_accepted() {
        assert_eq!(ConsentMarkerState::LegacyAccepted, evaluate(Some("2026-01-02 03:04:05"), CURRENT_HASH));
    }

    #[test]
    fn evaluate_matching_hash_returns_accepted() {
        let marker = format_marker(ACCEPTED_AT, CURRENT_HASH);
        assert_eq!(ConsentMarkerState::Accepted, evaluate(Some(&marker), CURRENT_HASH));
    }

    #[test]
    fn evaluate_hash_case_difference_returns_accepted() {
        let marker = format_marker(ACCEPTED_AT, &CURRENT_HASH.to_uppercase());
        assert_eq!(ConsentMarkerState::Accepted, evaluate(Some(&marker), CURRENT_HASH));
    }

    #[test]
    fn evaluate_different_hash_returns_outdated() {
        let marker = format_marker(ACCEPTED_AT, &"a".repeat(64));
        assert_eq!(ConsentMarkerState::Outdated, evaluate(Some(&marker), CURRENT_HASH));
    }

    #[test]
    fn evaluate_crlf_marker_returns_accepted() {
        let marker = format_marker(ACCEPTED_AT, CURRENT_HASH).replace('\n', "\r\n");
        assert_eq!(ConsentMarkerState::Accepted, evaluate(Some(&marker), CURRENT_HASH));
    }

    #[test]
    fn evaluate_marker_with_additional_lines_returns_accepted() {
        let marker = format!("source=previous\n{}comment=extra", format_marker(ACCEPTED_AT, CURRENT_HASH));
        assert_eq!(ConsentMarkerState::Accepted, evaluate(Some(&marker), CURRENT_HASH));
    }

    #[test]
    fn evaluate_hash_key_case_insensitive_returns_accepted() {
        let marker = format_marker(ACCEPTED_AT, CURRENT_HASH).replace("terms_sha256=", "TERMS_SHA256=");
        assert_eq!(ConsentMarkerState::Accepted, evaluate(Some(&marker), CURRENT_HASH));
    }

    #[test]
    fn extract_accepted_at_valid_first_line_returns_timestamp() {
        let marker = format_marker(ACCEPTED_AT, CURRENT_HASH);
        assert_eq!(Some(ACCEPTED_AT), extract_accepted_at(Some(&marker)));
    }

    #[test]
    fn extract_accepted_at_invalid_first_line_returns_fallback() {
        for content in [None, Some(""), Some("not-a-timestamp\nterms_sha256=0123"), Some("2026-02-30 03:04:05")] {
            assert_eq!(None, extract_accepted_at(content));
        }
    }
}
