//! 自带 WebView2 版安装包：本体 + 尾部 payload.zip（WhaleShell.exe + WebView2Runtime\）。
//! 流程：已装同版本则询问覆盖 / 直接启动 -> 条款 -> 确认安装 -> 解压 -> 桌面快捷方式 -> 启动本体 -> 清掉安装包自身。
//! 任一步拒绝或取消即退出，不写任何文件。

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    sync::Arc,
    thread,
};

use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};
use zip::ZipArchive;

use crate::{
    dialogs::{self, NoticeButton},
    logging,
    paths,
    payload::ByteRange,
    progress::{self, ProgressState},
    self_install::{self, APP_EXE_NAME},
    shell,
};

pub const RUNTIME_DIR: &str = "WebView2Runtime";

// start / len 是 payload.zip 在自身文件中的位置
pub fn run(start: u64, len: u64) {
    let self_path = paths::exe_path();
    let install_root = paths::install_root();
    let app_exe = install_root.join(APP_EXE_NAME);

    // 已经装好同版本：询问覆盖安装还是直接启动
    if self_install::installed_version_matches(&install_root) && install_root.join(RUNTIME_DIR).join("msedgewebview2.exe").is_file() {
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
            launch_installed(&app_exe, &install_root, false);
            return;
        }
    }

    // 首次安装：先弹条款，同意后再确认一次要安装的内容
    let mut consented = paths::consent_accepted();
    if !consented {
        if !dialogs::consent() {
            return;
        }
        consented = true;
    }
    if !confirm_install(&self_path, start, len, &install_root) {
        return;
    }

    let state = ProgressState::new();
    let worker_state = state.clone();
    let outcome = thread::scope(|scope| {
        let worker = scope.spawn(|| extract(worker_state, &self_path, start, len, &install_root));
        progress::run(state, true);
        worker.join().unwrap_or_else(|_| Err("安装线程异常退出。".to_owned()))
    });
    if let Err(message) = outcome {
        logging::write(&format!("自解压安装失败：{message}"));
        dialogs::ok("WhaleShell", &format!("安装失败，请重新下载后重试。\n\n{message}"));
        return;
    }

    // 安装成功：桌面只留快捷方式（便携模式不动桌面），安装包自身清掉
    if !paths::portable_mode() {
        if let Err(err) = shell::create_desktop_shortcut(&app_exe) {
            logging::write(&format!("创建桌面快捷方式失败：{err}"));
        }
    }
    if !paths::same_path(&self_path, &app_exe) {
        shell::delete_file_later(&self_path);
    }
    // 本次已同意条款，告诉本体别再弹一次；本体随后会自己写入同意标记
    if let Err(message) = shell::launch_installed(&app_exe, &install_root, consented) {
        dialogs::ok(
            "WhaleShell",
            &format!("WhaleShell 已安装到 {}，但启动失败，请手动运行其中的 WhaleShell.exe。\n{message}", install_root.display()),
        );
    }
}

// 解压前的二次确认：写清楚装到哪、占多大、要不要联网
fn confirm_install(self_path: &Path, start: u64, len: u64, install_root: &Path) -> bool {
    let megabytes = payload_bytes(self_path, start, len).unwrap_or(0) / 1_048_576;
    dialogs::ok_cancel(
        "WhaleShell — 确认安装",
        &format!(
            "即将把 WhaleShell 安装到：\n{}\n\n该版本自带运行环境，解压后约占用 {megabytes} MB 磁盘空间，安装完成后会自动启动。\n\
             安装内容全部来自本 exe 自带的数据，安装过程不联网。\n\n\
             点击“确定”开始安装；点击“取消”退出，不会写入任何文件。",
            install_root.display()
        ),
    )
}

fn payload_bytes(self_path: &Path, start: u64, len: u64) -> Option<u64> {
    let mut zip = ZipArchive::new(ByteRange::open(self_path, start, len).ok()?).ok()?;
    let mut total = 0;
    for index in 0..zip.len() {
        if let Ok(entry) = zip.by_index(index) {
            total += entry.size();
        }
    }
    Some(total)
}

fn extract(state: Arc<ProgressState>, self_path: &Path, start: u64, len: u64, install_root: &Path) -> Result<(), String> {
    let result = try_extract(&state, self_path, start, len, install_root);
    state.finish();
    result
}

fn try_extract(state: &ProgressState, self_path: &Path, start: u64, len: u64, install_root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(install_root).map_err(text)?;
    // 先解压到临时目录，全部成功后再整体替换，避免安装到一半留下残缺文件
    let staging = install_root.join(format!("staging-{}", std::process::id()));
    let result = (|| {
        std::fs::create_dir_all(&staging).map_err(text)?;
        unzip(state, self_path, start, len, &staging)?;
        move_into_place(&staging, install_root)
            .map_err(|err| format!("写入安装文件失败，请先关闭正在运行的 WhaleShell 后重试。\n{err}"))
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

fn unzip(state: &ProgressState, self_path: &Path, start: u64, len: u64, staging: &Path) -> Result<(), String> {
    let mut zip = ZipArchive::new(ByteRange::open(self_path, start, len).map_err(text)?).map_err(text)?;
    let mut total = 0;
    for index in 0..zip.len() {
        if let Ok(entry) = zip.by_index(index) {
            total += entry.size();
        }
    }
    state.set_status("正在安装 WhaleShell…", false);
    state.total.store(total as i64, std::sync::atomic::Ordering::Release);

    let (mut done, mut last_percent) = (0u64, -1i32);
    let mut buffer = vec![0u8; 80 * 1024];
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(text)?;
        // enclosed_name 已拒绝 .. 和绝对路径，防止安装包里藏路径穿越
        let Some(relative) = entry.enclosed_name() else {
            let name = entry.name().map(|name| name.into_owned()).unwrap_or_default();
            return Err(format!("安装包内含非法路径：{name}"));
        };
        let target = staging.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(text)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(text)?;
        }
        let mut output = File::create(&target).map_err(text)?;
        loop {
            let got = entry.read(&mut buffer).map_err(text)?;
            if got == 0 {
                break;
            }
            output.write_all(&buffer[..got]).map_err(text)?;
            done += got as u64;
            let value = (done * 1000 / total.max(1)).min(1000) as i32;
            if value / 10 != last_percent {
                last_percent = value / 10;
                state.downloaded.store(done as i64, std::sync::atomic::Ordering::Release);
            }
        }
    }
    Ok(())
}

// 运行时目录整体替换、本体覆盖、写版本记录
fn move_into_place(staging: &Path, install_root: &Path) -> Result<(), String> {
    fs::create_dir_all(install_root).map_err(text)?;
    let runtime_dest = install_root.join(RUNTIME_DIR);
    if runtime_dest.exists() {
        clear_readonly(&runtime_dest);
        fs::remove_dir_all(&runtime_dest).map_err(text)?;
    }
    fs::rename(staging.join(RUNTIME_DIR), &runtime_dest).map_err(text)?;

    let app_exe = install_root.join(APP_EXE_NAME);
    fs::copy(staging.join(APP_EXE_NAME), &app_exe).map_err(text)?;
    self_install::write_version_file(install_root, &app_exe).map_err(text)
}

// WebView2 运行时文件带只读属性，删除前要去掉
fn clear_readonly(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else { continue };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else { continue };
            if metadata.is_dir() {
                stack.push(entry.path());
            } else if metadata.permissions().readonly() {
                let mut permissions = metadata.permissions();
                permissions.set_readonly(false);
                let _ = fs::set_permissions(entry.path(), permissions);
            }
        }
    }
}

fn launch_installed(app_exe: &Path, install_root: &Path, consent_granted: bool) {
    if let Err(message) = shell::launch_installed(app_exe, install_root, consent_granted) {
        dialogs::ok("WhaleShell", &format!("无法启动已安装的程序：\n{message}"));
    }
}

fn text(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn move_into_place_installs_runtime_and_app() {
        let temp = TempDir::new("setup-move");
        let staging = temp.0.join("staging");
        let install_root = temp.0.join("WhaleShell");
        std::fs::create_dir_all(staging.join(RUNTIME_DIR)).unwrap();
        std::fs::write(staging.join(RUNTIME_DIR).join("msedgewebview2.exe"), b"runtime").unwrap();
        std::fs::write(staging.join(APP_EXE_NAME), b"app").unwrap();

        move_into_place(&staging, &install_root).unwrap();
        assert_eq!(b"app", std::fs::read(install_root.join(APP_EXE_NAME)).unwrap().as_slice());
        assert!(install_root.join(RUNTIME_DIR).join("msedgewebview2.exe").is_file());
        assert!(self_install::installed_version_matches(&install_root));

        // 覆盖安装：带只读属性的旧运行时被整体替换（staging 是重新解压出来的）
        std::fs::create_dir_all(staging.join(RUNTIME_DIR)).unwrap();
        std::fs::write(staging.join(RUNTIME_DIR).join("msedgewebview2.exe"), b"runtime").unwrap();
        std::fs::write(staging.join(APP_EXE_NAME), b"app").unwrap();
        let locked = install_root.join(RUNTIME_DIR).join("locked.dll");
        std::fs::write(&locked, b"old").unwrap();
        let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&locked, permissions).unwrap();
        move_into_place(&staging, &install_root).unwrap();
        assert!(!locked.exists());
    }

    #[test]
    fn missing_runtime_in_payload_fails_cleanly() {
        let temp = TempDir::new("setup-missing");
        let staging = temp.0.join("staging");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join(APP_EXE_NAME), b"app").unwrap();
        assert!(move_into_place(&staging, &temp.0.join("WhaleShell")).is_err());
    }
}
