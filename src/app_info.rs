//! 版本信息与内嵌条款。

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
// 与旧版程序集版本一致的四段写法，app_version.txt 用它
pub const VERSION_FULL: &str = concat!(env!("CARGO_PKG_VERSION"), ".0");
pub const USER_AGENT: &str = concat!("WhaleShell/", env!("CARGO_PKG_VERSION"));
// 条款正文单一来源：所有形态共用 terms.txt，哈希用于判断条款是否更新
pub const TERMS: &[u8] = include_bytes!("../terms.txt");

pub fn current_terms_hash() -> String {
    crate::consent::compute_terms_hash(TERMS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_release_1_2_0() {
        assert_eq!("1.2.0", VERSION);
        assert_eq!("1.2.0.0", VERSION_FULL);
    }

    #[test]
    fn user_agent_contains_version() {
        assert_eq!(format!("WhaleShell/{VERSION}"), USER_AGENT);
    }

    #[test]
    fn current_terms_hash_matches_format() {
        assert!(current_terms_hash().bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }
}
