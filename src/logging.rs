//! 运行日志：%LOCALAPPDATA%\WhaleShell\logs\app.log，超过 512 KB 轮换为 app.old.log。
//! 只记启动、导航失败、WebView2 进程异常等，不含登录凭据。

use std::{fs::OpenOptions, io::Write, path::{Path, PathBuf}, sync::Mutex};

#[cfg(test)]
use crate::test_support;

const MAX_SIZE: u64 = 512 * 1024;
// 下载线程等也会写日志，串行化
static LOCK: Mutex<()> = Mutex::new(());

pub fn dir() -> PathBuf {
    crate::paths::local_app_data().join("WhaleShell").join("logs")
}

pub fn file_path() -> PathBuf {
    dir().join("app.log")
}

pub fn write(message: &str) {
    write_line(&dir(), &crate::win::local_time_text_millis(), message);
}

fn write_line(dir: &Path, stamp: &str, message: &str) {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _ = try_write_line(dir, stamp, message);
}

fn try_write_line(dir: &Path, stamp: &str, message: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("app.log");
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_SIZE) {
        let old = dir.join("app.old.log");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&path, old)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    // UTF-8 无 BOM
    write!(file, "[{stamp}] {message}\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_lines_with_crlf() {
        let temp = test_support::TempDir::new("log-append");
        write_line(&temp.0, "2026-01-02 03:04:05.678", "第一条");
        write_line(&temp.0, "2026-01-02 03:04:06.000", "第二条");
        assert_eq!("[2026-01-02 03:04:05.678] 第一条\r\n[2026-01-02 03:04:06.000] 第二条\r\n", std::fs::read_to_string(temp.0.join("app.log")).unwrap());
    }

    #[test]
    fn rotates_when_over_limit() {
        let temp = test_support::TempDir::new("log-rotate");
        std::fs::write(temp.0.join("app.log"), "x".repeat(MAX_SIZE as usize + 1)).unwrap();
        write_line(&temp.0, "2026-01-02 03:04:05.000", "新的一条");
        assert_eq!(MAX_SIZE as usize + 1, std::fs::metadata(temp.0.join("app.old.log")).unwrap().len() as usize);
        assert_eq!("[2026-01-02 03:04:05.000] 新的一条\r\n", std::fs::read_to_string(temp.0.join("app.log")).unwrap());
    }
}
