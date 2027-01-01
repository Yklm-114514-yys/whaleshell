//! 缺少 WebView2 运行时的自动安装：先确认、再下载微软在线安装器、校验签名、提权静默安装、重检。

use std::{
    fs::OpenOptions,
    io::Write,
    path::Path,
    sync::Arc,
    thread,
    time::Duration,
};

use webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString;
use windows::{
    core::{HRESULT, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0},
        System::{
            Com::CoTaskMemFree,
            Threading::{GetExitCodeProcess, WaitForSingleObject},
        },
        UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
    },
};

use crate::{
    dialogs,
    downloader::{self, Stats},
    progress::ProgressState,
    verify, win,
};

pub const WEBVIEW2_BOOTSTRAPPER_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
pub const WEBVIEW2_OFFICIAL_PAGE: &str = "https://developer.microsoft.com/zh-cn/microsoft-edge/webview2/";
pub const WEBVIEW2_STANDALONE_URL: &str = "https://go.microsoft.com/fwlink/?LinkId=2124701";
pub const RELEASE_URL: &str = "https://github.com/Yklm-114514-yys/whaleshell/releases/latest";
const INSTALLER_MIN_BYTES: i64 = 1_000_000;

// 指定目录（自带运行时）或系统安装的运行时是否可用
pub fn webview2_available(browser_folder: Option<&str>) -> bool {
    let folder = browser_folder.map(win::to_utf16);
    let folder = folder.as_ref().map(|units| PCWSTR::from_raw(units.as_ptr())).unwrap_or(PCWSTR::null());
    let mut version = PWSTR::null();
    if unsafe { GetAvailableCoreWebView2BrowserVersionString(folder, &mut version) }.is_err() {
        return false;
    }
    unsafe { CoTaskMemFree(Some(version.0 as _)) };
    true
}

// 自带目录或系统安装的运行时任一可用即视为就绪
pub fn any_webview2_available(browser_folder: Option<&str>) -> bool {
    webview2_available(browser_folder) || webview2_available(None)
}

// 缺少 WebView2 时先弹确认（说明下载与安装的内容、体积、权限），确认后才下载安装；
// 装完仍缺或失败时给出重试与手动下载入口。返回 false 表示未就绪，调用方应退出且不建 data
pub fn ensure_webview2(browser_folder: Option<&str>) -> bool {
    if webview2_available(browser_folder) {
        return true;
    }
    // 未经确认不下载任何文件
    if !confirm_install() {
        return false;
    }

    loop {
        let outcome = install(browser_folder);
        match outcome {
            Outcome::Installed if any_webview2_available(browser_folder) => return true,
            Outcome::Cancelled => return false,
            Outcome::Installed => {
                const ERROR: &str = "安装程序已完成，但重新检测仍未发现 WebView2 运行时。";
                let message = format!(
                    "{ERROR}\n\n点击“是”重新下载并安装；点击“否”查看手动下载地址；点击“取消”退出程序。\n\n详细原因已记录：\n{}",
                    write_failure_log(browser_folder, ERROR, true)
                );
                if !retry_or_manual(&message) {
                    return false;
                }
            }
            Outcome::Failed(error) => {
                let message = format!(
                    "自动安装 WebView2 运行时失败：\n{error}\n\n点击“是”重试；点击“否”查看手动下载地址；点击“取消”退出程序。\n\n详细原因已记录：\n{}",
                    write_failure_log(browser_folder, &error, false)
                );
                if !retry_or_manual(&message) {
                    return false;
                }
            }
        }
    }
}

// 是 -> 重试；否 -> 打开手动下载入口后退出；取消 -> 退出
fn retry_or_manual(message: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};
    const YES: i32 = IDYES.0;
    const NO: i32 = IDNO.0;
    match dialogs::yes_no_cancel("WhaleShell", message) {
        YES => true,
        NO => {
            dialogs::manual_links();
            false
        }
        _ => false,
    }
}

fn confirm_install() -> bool {
    dialogs::ok_cancel(
        "WhaleShell — 确认下载并安装运行环境",
        "缺少运行环境：Microsoft Edge WebView2 运行时。\n\n\
         点击“确定”后，程序将联网从微软官方服务器下载在线安装器（约 2 MB），\
         并由它下载并安装 WebView2 运行时（约 150–300 MB，视系统而定）。\n\
         安装包会校验数字签名；安装过程需要管理员权限，可能弹出“用户账户控制”窗口。\n\n\
         点击“取消”将退出程序，不下载、不安装任何内容。",
    )
}

// 自动安装失败时把原因写进临时目录，便于用户反馈问题；返回日志路径
fn write_failure_log(browser_folder: Option<&str>, error: &str, recheck_failed: bool) -> String {
    let path = std::env::temp_dir().join("WhaleShell").join("install-error.log");
    let entry = format!(
        "[{}] 自动安装失败\n原因：{error}\n重检失败：{recheck_failed}\n自带运行时：{}\n系统运行时：{}\n\n",
        win::now_text(),
        browser_folder.unwrap_or("无（自带运行时缺失或不可用）"),
        if webview2_available(None) { "可用" } else { "不可用" },
    );
    let written = OpenOptions::new().create(true).append(true).open(&path).and_then(|mut file| writeln!(file, "{entry}"));
    written.map(|_| path.to_string_lossy().into_owned()).unwrap_or_else(|_| "（日志写入失败）".to_owned())
}

enum Outcome {
    Installed,
    Failed(String),
    Cancelled,
}

// 弹出进度窗口，在后台线程执行下载安装；窗口关闭时工作线程已结束
fn install(browser_folder: Option<&str>) -> Outcome {
    thread::scope(|scope| {
        let state = ProgressState::new();
        let stats = Arc::new(Stats::new());
        let (worker_state, worker_stats) = (state.clone(), stats.clone());
        let worker = scope.spawn(move || run_install(worker_state, &worker_stats, browser_folder));
        crate::progress::run(state, false);
        worker.join().unwrap_or(Outcome::Failed("安装线程异常退出。".to_owned()))
    })
}

fn run_install(state: Arc<ProgressState>, stats: &Stats, browser_folder: Option<&str>) -> Outcome {
    let outcome = try_install(&state, stats, browser_folder);
    state.finish();
    outcome
}

fn try_install(state: &Arc<ProgressState>, stats: &Stats, browser_folder: Option<&str>) -> Outcome {
    state.set_status("正在连接微软服务器，获取 WebView2 在线安装器（约 2 MB）…", true);
    let downloaded = match downloader::download(WEBVIEW2_BOOTSTRAPPER_URL, INSTALLER_MIN_BYTES, stats, state.cancel_flag()) {
        Ok(path) => path,
        Err(error) => return if state.cancel_requested() { Outcome::Cancelled } else { Outcome::Failed(error) },
    };

    let result = install_downloaded(state, &downloaded, browser_folder);
    downloader::cleanup(&downloaded);
    match result {
        Ok(()) => Outcome::Installed,
        Err(_) if state.cancel_requested() => Outcome::Cancelled,
        Err(error) => Outcome::Failed(error),
    }
}

fn install_downloaded(state: &ProgressState, installer: &Path, browser_folder: Option<&str>) -> Result<(), String> {
    state.set_status("正在校验安装包（数字签名）…", true);
    verify::verify(installer, None, INSTALLER_MIN_BYTES, true)?;

    // 进入安装阶段后不再允许取消
    state.set_cancelable(false);
    state.set_status(
        "正在安装 Microsoft Edge WebView2 运行时…\n微软安装器正在下载并安装运行时，可能需要几分钟；如弹出“用户账户控制”，请点击“是”。",
        true,
    );
    let code = launch_installer(installer, "/silent /install")?;
    if code != 0 && code != 3010 {
        return Err(if code == 1602 { "安装已被取消。".to_owned() } else { format!("安装程序返回错误代码 {code}。") });
    }

    state.set_status("正在确认安装结果…", true);
    // 微软安装器返回后系统注册表可能还没更新，多等一会儿再判定
    for _ in 0..30 {
        if any_webview2_available(browser_folder) {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

// 以管理员权限运行安装器并等待退出，返回退出码；UAC 被拒绝时给出明确原因
fn launch_installer(installer: &Path, args: &str) -> Result<u32, String> {
    let installer = win::to_utf16(&installer.to_string_lossy());
    let args = win::to_utf16(args);
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = windows::core::w!("runas");
    info.lpFile = PCWSTR::from_raw(installer.as_ptr());
    info.lpParameters = PCWSTR::from_raw(args.as_ptr());
    info.nShow = windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL.0 as i32;
    unsafe { ShellExecuteExW(&mut info) }.map_err(|err| {
        if err.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            "未授予管理员权限，自动安装已取消。".to_owned()
        } else {
            format!("无法启动安装程序：{err}")
        }
    })?;
    if info.hProcess.is_invalid() {
        return Err("无法获取安装进程。".to_owned());
    }

    let timeout = 20 * 60 * 1000;
    let mut code = 0u32;
    let waited = unsafe { WaitForSingleObject(info.hProcess, timeout) };
    let outcome = if waited == WAIT_OBJECT_0 {
        unsafe { GetExitCodeProcess(info.hProcess, &mut code) }.map_err(|err| format!("无法获取安装结果：{err}"))
    } else {
        Err("安装程序超过 20 分钟仍未结束，请稍后重新打开本程序重试。".to_owned())
    };
    unsafe {
        let _ = CloseHandle(info.hProcess);
    }
    outcome.map(|_| code)
}
