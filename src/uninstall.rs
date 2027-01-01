//! 卸载：本体以 --uninstall 运行。由「已安装的应用 / 控制面板」经注册表 UninstallString 调用，也可手动运行。
//! 第一段把自身复制到 %TEMP% 再执行（保证本体可从安装目录删除）；
//! 第二段（--child）关闭进程 -> 询问是否删除 data -> 清理目录 / 快捷方式 / 注册表 -> 延迟清理自己。
//! 不需要管理员权限；删不掉的锁定文件先标记重启后删除，不行再写 HKCU RunOnce 下次登录清理。

use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::CloseHandle,
        Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT},
        System::{
            Registry::{
                RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
                REG_OPTION_NON_VOLATILE, REG_SZ,
            },
            Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE},
        },
        UI::Shell::{FOLDERID_Desktop, FOLDERID_PublicDesktop, FOLDERID_RoamingAppData},
    },
};
use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};

use crate::{app, dialogs::{self, NoticeButton}, install_reg, paths, win};

const UNINSTALL_TITLE: &str = "WhaleShell 卸载";

pub fn run(args: &[String]) {
    // 原卸载器接受 --mode=install 参数，这里只是为了兼容旧的 UninstallString
    let exe_arg = args.iter().find_map(|arg| arg.strip_prefix("--exe=")).map(PathBuf::from);
    let child = args.iter().any(|arg| arg == "--child");

    let self_path = paths::exe_path();
    let temp_dir = std::env::temp_dir().join("WhaleShell-uninstall");

    // 第一段：复制自身到 %TEMP% 再执行
    if !child {
        let _ = fs::create_dir_all(&temp_dir);
        let copy = temp_dir.join("uninstall.exe");
        if let Err(err) = fs::copy(&self_path, &copy) {
            dialogs::ok(UNINSTALL_TITLE, &format!("无法启动卸载程序：复制到临时目录失败。\n{err}"));
            return;
        }
        let mut command = Command::new(&copy);
        command.arg("--child").arg("--uninstall");
        if let Some(exe) = &exe_arg {
            command.arg(format!("--exe={}", exe.display()));
        }
        if command.spawn().is_err() {
            dialogs::ok(UNINSTALL_TITLE, "无法启动卸载程序。");
        }
        return;
    }

    let root = paths::install_root();

    if !dialogs::ok_cancel(
        UNINSTALL_TITLE,
        "确定要卸载 WhaleShell 吗？\n\n将关闭正在运行的 WhaleShell 与它使用的 WebView2 进程，并删除已安装的程序文件。",
    ) {
        return;
    }

    // 1. 先关闭 WhaleShell 与私有 WebView2 进程
    kill_matching_processes(&root, exe_arg.as_deref());
    thread::sleep(Duration::from_millis(300));

    // 2. 询问是否删除本地数据
    let mut data_dirs = vec![root.join("data")];
    if let Some(exe) = &exe_arg {
        let second = exe.parent().unwrap_or(Path::new("")).join("data");
        if !paths::same_path(&second, &data_dirs[0]) {
            data_dirs.push(second);
        }
    }
    let existing: Vec<PathBuf> = data_dirs.into_iter().filter(|dir| dir.is_dir()).collect();
    let delete_data = if existing.is_empty() {
        false
    } else {
        let list: String = existing.iter().map(|dir| format!("  {}\n", dir.display())).collect();
        dialogs::notice(
            UNINSTALL_TITLE,
            &format!(
                "是否同时删除本地数据？\n\n本地数据包括登录状态、Cookie 与网页缓存（data 文件夹）：\n{list}\n\
                 点击“删除数据”将一并删除；点击“保留数据”则保留，下次安装可以继续使用。"
            ),
            &[
                NoticeButton { id: IDNO.0, label: "保留数据" },
                NoticeButton { id: IDYES.0, label: "删除数据" },
            ],
        ) == IDYES.0
    };

    // 3. 删除程序目录、私有 WebView2Runtime、data（若选择删除）、程序 exe、快捷方式、注册表
    let mut locked = Vec::new();
    let keep: &[PathBuf] = if delete_data { &[] } else { &existing };
    for dir in &existing {
        if delete_data && !path_under(dir, &root) {
            delete_tree(dir, &mut locked);
        }
    }
    delete_root_except(&root, keep, &mut locked);
    if let Some(exe) = exe_arg.as_deref().filter(|exe| exe.exists()) {
        make_writable(exe);
        if fs::remove_file(exe).is_err() {
            locked.push(exe.to_path_buf());
        }
    }

    let start_menu = win::known_folder(&FOLDERID_RoamingAppData)
        .join(r"Microsoft\Windows\Start Menu\Programs");
    let shortcuts = [
        start_menu.join("WhaleShell.lnk"),
        start_menu.join("WhaleShell").join("WhaleShell.lnk"),
        win::known_folder(&FOLDERID_Desktop).join("WhaleShell.lnk"),
        win::known_folder(&FOLDERID_PublicDesktop).join("WhaleShell.lnk"),
    ];
    for shortcut in shortcuts {
        let _ = fs::remove_file(shortcut);
    }
    let _ = fs::remove_dir(start_menu.join("WhaleShell"));
    install_reg::remove();

    // 4. 删不掉的锁定文件：先标记重启后删除，无权限时改写 RunOnce 下次登录清理
    let (mut need_reboot, mut need_run_once) = (false, false);
    for path in &locked {
        let wide = win::to_utf16(&path.to_string_lossy());
        let scheduled = unsafe { MoveFileExW(PCWSTR::from_raw(wide.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }.is_ok();
        if scheduled {
            need_reboot = true;
        } else {
            schedule_run_once(path);
            need_run_once = true;
        }
    }

    // 5. 完成提示
    let mut done = "WhaleShell 已卸载。".to_owned();
    if need_reboot {
        done += "\n\n部分文件目前仍被占用，已标记为在下次重启后自动删除。";
    } else if need_run_once {
        done += "\n\n部分文件目前仍被占用，已安排在下次登录后自动清理。";
    }
    dialogs::ok(UNINSTALL_TITLE, &done);

    // 6. 删除 %TEMP% 中的自己与临时目录（由隐藏 cmd 在本进程退出后清理）
    schedule_self_delete(&self_path, &temp_dir);
}

// 结束镜像路径位于 root 下的进程（WhaleShell 及其私有 WebView2），最多 5 轮直到不再有新进程
fn kill_matching_processes(root: &Path, exe_arg: Option<&Path>) {
    for _ in 0..5 {
        let mut killed = 0;
        for (pid, path) in app::process_paths() {
            let matches = path_under(&path, root) || exe_arg.is_some_and(|exe| paths::same_path(exe, &path));
            if !matches || pid == std::process::id() {
                continue;
            }
            if let Ok(handle) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
                let terminated = unsafe { TerminateProcess(handle, 0) }.is_ok();
                unsafe { let _ = CloseHandle(handle); }
                if terminated {
                    killed += 1;
                }
            }
        }
        if killed == 0 {
            return;
        }
        thread::sleep(Duration::from_millis(400));
    }
}

fn path_under(path: &Path, dir: &Path) -> bool {
    let (path, dir) = (path.to_string_lossy().to_lowercase(), dir.to_string_lossy().to_lowercase());
    path.strip_prefix(&dir).is_some_and(|rest| rest.starts_with(['\\', '/']))
}

fn make_writable(path: &Path) {
    if let Ok(metadata) = fs::metadata(path) {
        let mut permissions = metadata.permissions();
        if permissions.readonly() {
            permissions.set_readonly(false);
            let _ = fs::set_permissions(path, permissions);
        }
    }
}

fn delete_tree(path: &Path, locked: &mut Vec<PathBuf>) {
    let Ok(metadata) = fs::symlink_metadata(path) else { return };
    if metadata.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                delete_tree(&entry.path(), locked);
            }
        }
        let _ = fs::remove_dir(path).inspect_err(|_| locked.push(path.to_path_buf()));
    } else {
        make_writable(path);
        let _ = fs::remove_file(path).inspect_err(|_| locked.push(path.to_path_buf()));
    }
}

// 删除 root 下除 keep 之外的所有内容；keep 里没有 root 内的路径时连 root 一起删
fn delete_root_except(root: &Path, keep: &[PathBuf], locked: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !keep.iter().any(|kept| paths::same_path(kept, &path)) {
            delete_tree(&path, locked);
        }
    }
    let keep_inside = keep.iter().any(|kept| path_under(kept, root));
    if !keep_inside {
        let _ = fs::remove_dir(root).inspect_err(|_| locked.push(root.to_path_buf()));
    }
}

// 写 HKCU RunOnce，下次登录时由 cmd 清理（删除目录或文件）
fn schedule_run_once(path: &Path) {
    let command = if path.is_dir() {
        format!("cmd.exe /c rd /s /q \"{}\"", path.display())
    } else {
        format!("cmd.exe /c del /f /q \"{}\"", path.display())
    };
    let wide = win::to_utf16(&command);
    let mut key = HKEY::default();
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\RunOnce"),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    };
    if created.is_err() {
        return;
    }
    unsafe {
        let _ = RegSetValueExW(key, w!("WhaleShellCleanup"), None, REG_SZ, Some(&wide.align_to::<u8>().1));
        let _ = RegCloseKey(key);
    }
}

// 隐藏窗口的 cmd：等本进程退出后删除 %TEMP% 中的卸载器与临时目录
fn schedule_self_delete(self_exe: &Path, temp_dir: &Path) {
    let comspec = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
    let command = format!(
        "/d /c for /l %i in (1,1,90) do @(ping -n 2 127.0.0.1 >nul & del /f /q \"%WHALESHELL_DELETE%\" >nul 2>nul & if not exist \"%WHALESHELL_DELETE%\" (rd /s /q \"%WHALESHELL_DELETE_DIR%\" >nul 2>nul & exit))"
    );
    let spawned = Command::new(comspec)
        .raw_arg(command)
        .env("WHALESHELL_DELETE", self_exe)
        .env("WHALESHELL_DELETE_DIR", temp_dir)
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let _ = spawned;
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_under_requires_separator() {
        let root = Path::new(r"C:\Users\Me\AppData\Local\WhaleShell");
        assert!(path_under(Path::new(r"C:\Users\Me\AppData\Local\WhaleShell\WebView2Runtime\x.dll"), root));
        assert!(path_under(Path::new(r"c:\users\me\appdata\local\whaleshell\WhaleShell.exe"), root));
        assert!(!path_under(Path::new(r"C:\Users\Me\AppData\Local\WhaleShellOther\x.dll"), root));
        assert!(!path_under(root, root));
    }

    #[test]
    fn delete_root_except_keeps_data() {
        let temp = crate::test_support::TempDir::new("uninstall-keep");
        let root = temp.0.join("WhaleShell");
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("WebView2Runtime")).unwrap();
        fs::write(root.join("WhaleShell.exe"), b"app").unwrap();
        fs::write(root.join("data").join("cookie"), b"c").unwrap();
        fs::write(root.join("WebView2Runtime").join("r.dll"), b"r").unwrap();

        let mut locked = Vec::new();
        delete_root_except(&root, &[root.join("data")], &mut locked);
        assert!(locked.is_empty(), "{locked:?}");
        assert!(root.join("data").join("cookie").is_file());
        assert!(!root.join("WebView2Runtime").exists());
        assert!(!root.join("WhaleShell.exe").exists());
        assert!(root.is_dir());

        let mut locked = Vec::new();
        delete_root_except(&root, &[], &mut locked);
        assert!(locked.is_empty(), "{locked:?}");
        assert!(!root.exists());
    }
}
