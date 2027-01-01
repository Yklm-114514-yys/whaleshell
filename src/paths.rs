//! 数据目录、条款同意标记与安装目录的路径规则。

use std::path::{Path, PathBuf};

use crate::consent::{self, ConsentMarkerState};
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

pub fn exe_dir() -> PathBuf {
    exe_path().parent().map(Path::to_path_buf).unwrap_or_default()
}

// 环境变量指定的基础目录优先：本体从别处释放运行时，data 仍落在指定位置
pub fn base_dir() -> PathBuf {
    match std::env::var_os("WHALESHELL_BASE_DIR") {
        Some(value) if !value.to_string_lossy().trim().is_empty() => PathBuf::from(value),
        _ => exe_dir(),
    }
}

pub fn local_app_data() -> PathBuf {
    crate::win::known_folder(&FOLDERID_LocalAppData)
}

// 安装目录：%LOCALAPPDATA%\WhaleShell；便携模式（见 portable_mode）改用 WHALESHELL_BASE_DIR，不碰真实安装
pub fn install_root() -> PathBuf {
    if portable_mode() {
        base_dir()
    } else {
        local_app_data().join("WhaleShell")
    }
}

// 开发验证用：WHALESHELL_PORTABLE=1 时不自安装、不参与单实例、不登记卸载项、不动桌面快捷方式，
// 数据目录与安装目录都由 WHALESHELL_BASE_DIR 指定，WHALESHELL_BROWSER_ARGS 作为浏览器启动参数（如远程调试端口），
// 方便在不碰已安装版本的前提下运行
pub fn portable_mode() -> bool {
    std::env::var("WHALESHELL_PORTABLE").is_ok_and(|value| value == "1")
}

pub fn exe_data() -> PathBuf {
    base_dir().join("data")
}

pub fn fallback_data() -> PathBuf {
    local_app_data().join("WhaleShell").join("data")
}

// Windows 路径不区分大小写
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

pub fn is_in_install_dir(exe: &Path) -> bool {
    same_path(exe, &install_root().join("WhaleShell.exe"))
}

// 依次在各目录找标记文件，找到即按其内容判定
pub fn marker_state_in(dirs: &[PathBuf]) -> ConsentMarkerState {
    let hash = current_terms_hash();
    for dir in dirs {
        if let Ok(bytes) = std::fs::read(dir.join(consent::FILE_NAME)) {
            return consent::evaluate(Some(&String::from_utf8_lossy(&bytes)), &hash);
        }
    }
    ConsentMarkerState::Missing
}

pub fn marker_state() -> ConsentMarkerState {
    marker_state_in(&[exe_data(), fallback_data()])
}

// 原生引导/安装包已弹过条款并得到同意时用环境变量告知，避免同一次启动重复弹窗
pub fn consent_accepted() -> bool {
    std::env::var("WHALESHELL_CONSENT_GRANTED").is_ok_and(|value| value == "1")
        || state_accepts(marker_state())
}

fn state_accepts(state: ConsentMarkerState) -> bool {
    matches!(state, ConsentMarkerState::Accepted | ConsentMarkerState::LegacyAccepted)
}

// exe 同级的 data 不可写时退回 %LOCALAPPDATA%\WhaleShell\data
pub fn resolve_data_dir() -> PathBuf {
    let primary = exe_data();
    if std::fs::create_dir_all(&primary).is_ok() {
        return primary;
    }
    let fallback = fallback_data();
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

// 条款已同意、依赖就绪后调用：写入同意时间（旧标记沿用原时间）
pub fn ensure_consent_marker() {
    ensure_consent_marker_in(&[exe_data(), fallback_data()], &resolve_data_dir());
}

pub fn ensure_consent_marker_in(search_dirs: &[PathBuf], data_dir: &Path) {
    let state = marker_state_in(search_dirs);
    if state == ConsentMarkerState::Accepted {
        return;
    }
    let legacy = if state == ConsentMarkerState::LegacyAccepted {
        search_dirs.iter().find_map(|dir| read_marker(&dir.join(consent::FILE_NAME)))
    } else {
        None
    };
    let _ = std::fs::create_dir_all(data_dir);
    let _ = write_marker(data_dir, &accepted_at_text(legacy.as_deref()));
}

pub fn write_consent_marker_if_needed(data_dir: &Path) {
    let existing = read_marker(&data_dir.join(consent::FILE_NAME));
    let hash = current_terms_hash();
    let state = match &existing {
        Some(text) => consent::evaluate(Some(text), &hash),
        None => ConsentMarkerState::Missing,
    };
    if state == ConsentMarkerState::Accepted {
        return;
    }
    let _ = std::fs::create_dir_all(data_dir);
    let legacy = if state == ConsentMarkerState::LegacyAccepted { existing } else { None };
    let _ = write_marker(data_dir, &accepted_at_text(legacy.as_deref()));
}

fn read_marker(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

// 旧标记里的合法时间原样保留，否则用当前时间
fn accepted_at_text(legacy: Option<&str>) -> String {
    consent::extract_accepted_at(legacy)
        .map(str::to_owned)
        .unwrap_or_else(crate::win::now_text)
}

fn write_marker(data_dir: &Path, accepted_at: &str) -> std::io::Result<()> {
    use std::io::Write;
    // UTF-8 无 BOM
    std::fs::File::create(data_dir.join(consent::FILE_NAME))?
        .write_all(consent::format_marker(accepted_at, &current_terms_hash()).as_bytes())
}

pub fn current_terms_hash() -> String {
    crate::app_info::current_terms_hash()
}

#[cfg(test)]
mod tests {
    use crate::test_support::TempDir;
    use super::*;

    #[test]
    fn marker_state_missing_without_file() {
        let temp = TempDir::new("missing");
        assert_eq!(ConsentMarkerState::Missing, marker_state_in(&[temp.0.clone()]));
    }

    #[test]
    fn ensure_consent_marker_writes_accepted_marker() {
        let temp = TempDir::new("accepted");
        ensure_consent_marker_in(&[temp.0.clone()], &temp.0);
        let bytes = std::fs::read(temp.0.join(consent::FILE_NAME)).unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert_eq!(ConsentMarkerState::Accepted, consent::evaluate(Some(&text), &current_terms_hash()));
        // UTF-8 无 BOM
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    }

    #[test]
    fn ensure_consent_marker_keeps_legacy_timestamp() {
        let temp = TempDir::new("legacy");
        std::fs::write(temp.0.join(consent::FILE_NAME), "2026-01-02 03:04:05").unwrap();
        assert_eq!(ConsentMarkerState::LegacyAccepted, marker_state_in(&[temp.0.clone()]));
        ensure_consent_marker_in(&[temp.0.clone()], &temp.0);
        let text = std::fs::read_to_string(temp.0.join(consent::FILE_NAME)).unwrap();
        assert_eq!(consent::format_marker("2026-01-02 03:04:05", &current_terms_hash()), text);
    }

    #[test]
    fn ensure_consent_marker_rewrites_outdated_hash() {
        let temp = TempDir::new("outdated");
        std::fs::write(
            temp.0.join(consent::FILE_NAME),
            consent::format_marker("2026-01-02 03:04:05", &"a".repeat(64)),
        )
        .unwrap();
        assert_eq!(ConsentMarkerState::Outdated, marker_state_in(&[temp.0.clone()]));
        ensure_consent_marker_in(&[temp.0.clone()], &temp.0);
        assert_eq!(ConsentMarkerState::Accepted, marker_state_in(&[temp.0.clone()]));
    }

    #[test]
    fn write_consent_marker_if_needed_creates_data_dir() {
        let temp = TempDir::new("write-if-needed");
        let data = temp.0.join("data");
        write_consent_marker_if_needed(&data);
        assert_eq!(ConsentMarkerState::Accepted, marker_state_in(&[data]));
    }

    #[test]
    fn later_search_dir_is_fallback() {
        let temp = TempDir::new("fallback");
        let dirs = [temp.0.join("none"), temp.0.clone()];
        std::fs::write(temp.0.join(consent::FILE_NAME), "2026-01-02 03:04:05").unwrap();
        assert_eq!(ConsentMarkerState::LegacyAccepted, marker_state_in(&dirs));
    }

    #[test]
    fn state_accepts_only_consented() {
        assert!(state_accepts(ConsentMarkerState::Accepted));
        assert!(state_accepts(ConsentMarkerState::LegacyAccepted));
        assert!(!state_accepts(ConsentMarkerState::Missing));
        assert!(!state_accepts(ConsentMarkerState::Outdated));
    }

    #[test]
    fn same_path_ignores_case() {
        assert!(same_path(Path::new(r"C:\Users\Me\WhaleShell.exe"), Path::new(r"c:\users\me\whaleshell.exe")));
        assert!(!same_path(Path::new(r"C:\a.exe"), Path::new(r"C:\a.exe.bak")));
    }
}
