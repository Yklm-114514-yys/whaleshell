//! 轻量版本体从安装目录之外运行时当作安装包：
//! 弹条款 -> 复制本体到安装目录 -> 写 app_version -> 建桌面快捷方式 -> 启动安装后的本体 -> 清掉安装包自身。

use std::path::{Path, PathBuf};

use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};

use crate::{app_info, dialogs::{self, NoticeButton}, logging, paths, shell};

// 安装目录里的 WhaleShell.exe 与「版本|本体大小」记录
pub const APP_EXE_NAME: &str = "WhaleShell.exe";
pub const VERSION_FILE: &str = "app_version.txt";

pub fn install_from_package(self_path: &Path) {
    let install_root = paths::install_root();
    let app_exe = install_root.join(APP_EXE_NAME);

    if !paths::consent_accepted() && !dialogs::consent() {
        return;
    }

    if app_exe.exists() {
        let text = format!(
            "WhaleShell 已安装到：\n{}\n\n点击“覆盖安装”重新安装（保留 data 数据）；点击“直接启动”打开已安装的程序。",
            install_root.display()
        );
        let choice = dialogs::notice(
            "WhaleShell — 已安装",
            &text,
            &[
                NoticeButton { id: IDYES.0, label: "覆盖安装" },
                NoticeButton { id: IDNO.0, label: "直接启动" },
            ],
        );
        if choice != IDYES.0 {
            launch_installed(&app_exe, &install_root);
            return;
        }
    }

    if let Err(message) = copy_into_place(self_path, &app_exe) {
        dialogs::ok("WhaleShell", &format!("安装失败：\n{message}"));
        return;
    }

    if let Err(err) = write_version_file(&install_root, &app_exe) {
        logging::write(&format!("写入版本记录失败：{err}"));
    }
    let data_dir = install_root.join("data");
    let _ = std::fs::create_dir_all(&data_dir);
    paths::write_consent_marker_if_needed(&data_dir);

    if let Err(err) = shell::create_desktop_shortcut(&app_exe) {
        logging::write(&format!("创建桌面快捷方式失败：{err}"));
    }
    launch_installed(&app_exe, &install_root);
    shell::delete_file_later(self_path);
}

// 先写临时文件再替换，避免留下半个本体；本体正在运行时替换会失败
fn copy_into_place(self_path: &Path, app_exe: &Path) -> Result<(), String> {
    let install_dir = app_exe.parent().ok_or("安装目录无效。")?;
    std::fs::create_dir_all(install_dir).map_err(|err| err.to_string())?;
    let mut temp = app_exe.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::copy(self_path, &temp).map_err(|err| err.to_string())?;
    std::fs::rename(&temp, app_exe).map_err(|err| {
        let _ = std::fs::remove_file(&temp);
        err.to_string()
    })
}

// 版本号相同也可能是旧构建：同时记录本体大小，大小不符就重装
pub fn write_version_file(install_root: &Path, app_exe: &Path) -> std::io::Result<()> {
    let size = std::fs::metadata(app_exe)?.len();
    std::fs::write(install_root.join(VERSION_FILE), format!("{}|{size}", app_info::VERSION_FULL))
}

// 与 app_version.txt 核对：本体存在且「版本|大小」都吻合才算装好了当前版本
pub fn installed_version_matches(install_root: &Path) -> bool {
    let app_exe = install_root.join(APP_EXE_NAME);
    let Ok(size) = std::fs::metadata(&app_exe).map(|meta| meta.len()) else { return false };
    let Ok(recorded) = std::fs::read_to_string(install_root.join(VERSION_FILE)) else { return false };
    recorded.trim() == format!("{}|{size}", app_info::VERSION_FULL)
}

fn launch_installed(app_exe: &Path, install_root: &Path) {
    if let Err(message) = shell::launch_installed(app_exe, install_root, false) {
        dialogs::ok("WhaleShell", &format!("无法启动已安装的程序：\n{message}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_file_round_trips() {
        let temp = crate::test_support::TempDir::new("version-file");
        let app_exe = temp.0.join(APP_EXE_NAME);
        std::fs::write(&app_exe, [0u8; 1234]).unwrap();
        write_version_file(&temp.0, &app_exe).unwrap();
        assert_eq!(format!("{}|1234", app_info::VERSION_FULL), std::fs::read_to_string(temp.0.join(VERSION_FILE)).unwrap());
        assert!(installed_version_matches(&temp.0));
    }

    #[test]
    fn version_mismatch_when_size_or_version_differs() {
        let temp = crate::test_support::TempDir::new("version-mismatch");
        let app_exe = temp.0.join(APP_EXE_NAME);
        std::fs::write(&app_exe, [0u8; 10]).unwrap();
        assert!(!installed_version_matches(&temp.0));
        std::fs::write(temp.0.join(VERSION_FILE), "1.1.2.0|10").unwrap();
        assert!(!installed_version_matches(&temp.0));
        std::fs::write(&app_exe, [0u8; 11]).unwrap();
        std::fs::write(temp.0.join(VERSION_FILE), format!("{}|10", app_info::VERSION_FULL)).unwrap();
        assert!(!installed_version_matches(&temp.0));
    }

    #[test]
    fn copy_into_place_replaces_existing() {
        let temp = crate::test_support::TempDir::new("copy-in-place");
        let source = temp.0.join("WhaleShell-1.2.0-light.exe");
        std::fs::write(&source, b"new build").unwrap();
        let target = temp.0.join("WhaleShell.exe");
        std::fs::write(&target, b"old build!").unwrap();
        copy_into_place(&source, &target).unwrap();
        assert_eq!(b"new build", std::fs::read(&target).unwrap().as_slice());
        assert!(!temp.0.join("WhaleShell.exe.tmp").exists());
    }
}
