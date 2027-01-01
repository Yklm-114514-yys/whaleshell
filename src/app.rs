//! 正常启动流程：单实例 → 条款 → WebView2 就绪 → 登记卸载项 → 主窗口。

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::Duration,
};

use windows::{
    core::{w, BOOL},
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{
                CreateMutexW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindow, GetWindowThreadProcessId, GetWindowTextLengthW, GW_OWNER, IsWindowVisible,
            SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
        },
    },
};

use crate::{app_info, deps, dialogs, logging, paths, self_install, window};

const SINGLE_INSTANCE_NAME: windows::core::PCWSTR = w!("Local\\WhaleShell.SingleInstance");
// 互斥体句柄按数值保存（HANDLE 不是 Send）
static SINGLE_INSTANCE: Mutex<usize> = Mutex::new(0);

pub fn run() {
    let self_path = paths::exe_path();
    let portable = paths::portable_mode();

    // 单文件本体在安装目录之外运行时当作安装包：装到 %LOCALAPPDATA%\WhaleShell 再启动
    if !portable && !paths::is_in_install_dir(&self_path) {
        self_install::install_from_package(&self_path);
        return;
    }

    if !portable && !acquire_single_instance() {
        activate_existing_instance(&self_path);
        return;
    }

    logging::write(&format!("启动：版本 {}，exe：{}", app_info::VERSION, self_path.display()));
    let browser_folder = bundled_runtime_folder();
    let missing_webview2 = !deps::webview2_available(browser_folder.as_deref());

    // 首次启动：先弹免责声明与法律条款；拒绝则直接退出，不下载、不安装、不建 data
    if !paths::consent_accepted() && !dialogs::consent() {
        return;
    }
    // 缺少 WebView2：先弹确认说明要下载安装什么，用户再点一次确认才开工；取消则退出，同样不建 data
    if missing_webview2 && !deps::ensure_webview2(browser_folder.as_deref()) {
        return;
    }
    // 条款已同意、依赖就绪，此时才创建 data 并记录同意时间
    paths::ensure_consent_marker();
    if !portable {
        crate::install_reg::ensure();
    }

    let browser_args = portable.then(|| std::env::var("WHALESHELL_BROWSER_ARGS").ok()).flatten();
    window::run(browser_folder, browser_args);
}

// 放弃单实例互斥体（重启程序前调用，让新实例能成为唯一实例）
pub fn release_single_instance() {
    let handle = {
        let mut guard = SINGLE_INSTANCE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::replace(&mut *guard, 0)
    };
    if handle != 0 {
        unsafe {
            let _ = CloseHandle(HANDLE(handle as _));
        }
    }
}

// true = 本进程是唯一实例
fn acquire_single_instance() -> bool {
    let handle = unsafe { CreateMutexW(None, true, SINGLE_INSTANCE_NAME).unwrap_or_default() };
    if handle.is_invalid() {
        // 拿不到互斥体也不阻止运行
        return true;
    }
    let created_new = unsafe { GetLastError() } != ERROR_ALREADY_EXISTS;
    *SINGLE_INSTANCE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = handle.0 as usize;
    created_new
}

// 自带运行时目录：只有目录里的 WebView2 确实可用时才采用，否则交给系统运行时；
// 避免「目录存在但不可用」时误判为缺失并反复走下载安装
pub fn bundled_runtime_folder() -> Option<String> {
    let dir = paths::exe_dir().join("WebView2Runtime");
    if !dir.join("msedgewebview2.exe").is_file() {
        return None;
    }
    let text = dir.to_string_lossy().into_owned();
    deps::webview2_available(Some(&text)).then_some(text)
}

// 再次启动时激活已运行的主窗口：按「进程名 WhaleShell、路径与自身相同」找进程，最多等 3 秒
fn activate_existing_instance(self_path: &Path) {
    for attempt in 0..10 {
        let current = unsafe { GetCurrentProcessId() };
        for (pid, path) in processes_named("WhaleShell") {
            if pid == current || !paths::same_path(&path, self_path) {
                continue;
            }
            if let Some(hwnd) = find_main_window(pid) {
                unsafe {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
                return;
            }
        }
        if attempt < 9 {
            thread::sleep(Duration::from_millis(300));
        }
    }
}

// 所有能查询到路径的进程：(pid, exe 路径)
pub(crate) fn process_paths() -> Vec<(u32, PathBuf)> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if let Ok(path) = process_path(entry.th32ProcessID) {
                found.push((entry.th32ProcessID, path));
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

// 进程名 = exe 文件名去扩展名（与 Process.GetProcessesByName 一致）
fn processes_named(stem: &str) -> Vec<(u32, PathBuf)> {
    process_paths()
        .into_iter()
        .filter(|(_, path)| path.file_stem().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(stem)))
        .collect()
}

fn process_path(pid: u32) -> Result<PathBuf, ()> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(|_| ())?;
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    let queried = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR::from_raw(buffer.as_mut_ptr()), &mut length) };
    unsafe { let _ = CloseHandle(process); }
    queried.map_err(|_| ())?;
    buffer.truncate(length as usize);
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer)))
}

// 进程可能有多个顶层窗口（含无标题的 WebView2 浮层），按「可见、无宿主、有标题」挑真正的主窗口
fn find_main_window(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    #[allow(unsafe_op_in_unsafe_fn)]
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut window_pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut window_pid)) };
        let is_main = unsafe {
            window_pid == search.pid
                && IsWindowVisible(hwnd).as_bool()
                && GetWindow(hwnd, GW_OWNER).map(|owner| owner.0.is_null()).unwrap_or(false)
                && GetWindowTextLengthW(hwnd) > 0
        };
        if is_main {
            search.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut search = Search { pid, found: None };
    unsafe { EnumWindows(Some(callback), LPARAM(&mut search as *mut Search as isize)) }.ok();
    search.found
}
