//! 外壳操作：启动进程、桌面快捷方式、用完删除自身。

use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use windows::{
    core::{w, Interface, PCWSTR},
    Win32::{
        System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER},
        UI::Shell::{FOLDERID_Desktop, IShellLinkW, ShellLink},
    },
};

use crate::win;

// 以指定工作目录启动（不走 ShellExecute，不弹控制台）
pub fn launch(exe: &Path, working_dir: &Path) -> Result<(), String> {
    Command::new(exe)
        .current_dir(working_dir)
        .spawn()
        .map(|_| ())
        .map_err(|err| err.to_string())
}

// 启动安装目录里的本体；本次已同意条款时告知本体别再弹一次（本体随后会自己写入同意标记）
pub fn launch_installed(app_exe: &Path, install_dir: &Path, consent_granted: bool) -> Result<(), String> {
    let mut command = Command::new(app_exe);
    command.current_dir(install_dir);
    if consent_granted {
        command.env("WHALESHELL_CONSENT_GRANTED", "1");
    }
    command.spawn().map(|_| ()).map_err(|err| err.to_string())
}

// 在桌面创建（或覆盖）WhaleShell.lnk，指向安装目录里的本体
pub fn create_desktop_shortcut(target: &Path) -> Result<(), String> {
    let desktop: PathBuf = win::known_folder(&FOLDERID_Desktop);
    let shortcut = desktop.join("WhaleShell.lnk");
    let target_text = target.to_string_lossy().into_owned();
    let target_wide = win::to_utf16(&target_text);
    let dir_wide = win::to_utf16(&target.parent().unwrap_or(Path::new("")).to_string_lossy());
    let shortcut_wide = win::to_utf16(&shortcut.to_string_lossy());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|err| err.to_string())?;
        link.SetPath(PCWSTR::from_raw(target_wide.as_ptr())).map_err(|err| err.to_string())?;
        link.SetWorkingDirectory(PCWSTR::from_raw(dir_wide.as_ptr())).map_err(|err| err.to_string())?;
        link.SetIconLocation(PCWSTR::from_raw(target_wide.as_ptr()), 0).map_err(|err| err.to_string())?;
        link.SetDescription(w!("WhaleShell")).map_err(|err| err.to_string())?;
        let file: IPersistFile = link.cast().map_err(|err| err.to_string())?;
        file.Save(PCWSTR::from_raw(shortcut_wide.as_ptr()), true).map_err(|err| err.to_string())?;
    }
    Ok(())
}

// 进程退出后由隐藏 cmd 删除文件（用于安装完成后清掉安装包 exe 自身）。
// 路径通过环境变量传递、不拼进命令行，路径里的特殊字符不会破坏命令。
pub fn delete_file_later(path: &Path) {
    let comspec = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
    const COMMAND: &str =
        "/d /c for /l %i in (1,1,60) do @(ping -n 2 127.0.0.1 >nul & del /f /q \"%WHALESHELL_DELETE%\" >nul 2>nul & if not exist \"%WHALESHELL_DELETE%\" exit)";
    let spawned = Command::new(comspec)
        .raw_arg(COMMAND)
        .env("WHALESHELL_DELETE", path)
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let _ = spawned;
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// 递归统计目录占用字节数；读不到的文件按 0 计
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else { continue };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else { continue };
            if metadata.is_dir() {
                stack.push(entry.path());
            } else {
                total += metadata.len();
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_size_sums_files_recursively() {
        let temp = crate::test_support::TempDir::new("dir-size");
        std::fs::write(temp.0.join("a.bin"), [0u8; 10]).unwrap();
        std::fs::create_dir(temp.0.join("sub")).unwrap();
        std::fs::write(temp.0.join("sub").join("b.bin"), [0u8; 7]).unwrap();
        assert_eq!(17, dir_size(&temp.0));
        assert_eq!(0, dir_size(&temp.0.join("missing")));
    }

    #[test]
    fn shortcut_is_created_for_existing_file() {
        // 测试跑在独立线程上，COM 要在这里初始化
        win::init();
        let temp = crate::test_support::TempDir::new("shortcut");
        let target = temp.0.join("WhaleShell.exe");
        std::fs::write(&target, b"MZ").unwrap();
        // 快捷方式写到临时目录里的副本路径：直接验证 COM 流程可走通（桌面不落文件）
        let wide = win::to_utf16(&target.to_string_lossy());
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(PCWSTR::from_raw(wide.as_ptr())).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            let shortcut = temp.0.join("test.lnk");
            let shortcut_wide = win::to_utf16(&shortcut.to_string_lossy());
            file.Save(PCWSTR::from_raw(shortcut_wide.as_ptr()), true).unwrap();
            assert!(shortcut.is_file());
        }
    }
}
