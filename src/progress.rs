//! 带进度条的窗口：下载安装 WebView2 运行时、自解压安装两种布局。
//! 工作线程通过 Arc<ProgressState> 更新状态并 PostMessage 通知，窗口在 UI 线程按定时器刷新。

use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicPtr, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Controls::{PBM_SETMARQUEE, PBM_SETPOS, PBM_SETRANGE32, PBS_MARQUEE, PBS_SMOOTH, PROGRESS_CLASSW},
            Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::{
                DefWindowProcW, DestroyWindow, GetWindowLongPtrW, GWL_STYLE, KillTimer, PostMessageW, SendMessageW,
                SetTimer, SetWindowLongPtrW, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_TIMER,
                WINDOW_EX_STYLE, WINDOW_STYLE, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
            },
        },
    },
};

use crate::win;

const WM_APP_STATUS: u32 = WM_APP + 1;
const WM_APP_DONE: u32 = WM_APP + 2;
const ID_TIMER: usize = 1;
const ID_CANCEL: usize = 1001;
const PLAIN: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);
// STATIC 右对齐
const SS_RIGHT: u32 = 0x2;

// 工作线程与进度窗口共享的状态
pub struct ProgressState {
    text: Mutex<String>,
    marquee: AtomicBool,
    pub downloaded: AtomicI64,
    pub total: AtomicI64,
    cancel_requested: AtomicBool,
    cancelable: AtomicBool,
    finished: AtomicBool,
    hwnd: AtomicPtr<c_void>,
}

impl ProgressState {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            text: Mutex::new(String::new()),
            marquee: AtomicBool::new(true),
            downloaded: AtomicI64::new(0),
            total: AtomicI64::new(0),
            cancel_requested: AtomicBool::new(false),
            cancelable: AtomicBool::new(true),
            finished: AtomicBool::new(false),
            hwnd: AtomicPtr::new(std::ptr::null_mut()),
        })
    }

    // marquee = true 时进度条来回滚动（进度未知），false 时按 downloaded / total 显示
    pub fn set_status(&self, text: &str, marquee: bool) {
        *self.text.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = text.to_owned();
        self.marquee.store(marquee, Ordering::Release);
        self.post(WM_APP_STATUS);
    }

    // 安装阶段不允许取消
    pub fn set_cancelable(&self, cancelable: bool) {
        self.cancelable.store(cancelable, Ordering::Release);
        self.post(WM_APP_STATUS);
    }

    pub fn cancel_requested(&self) -> bool {
        self.cancel_requested.load(Ordering::Acquire)
    }

    // 供下载器轮询
    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel_requested
    }

    // 工作线程结束时调用：关闭窗口
    pub fn finish(&self) {
        self.finished.store(true, Ordering::Release);
        self.post(WM_APP_DONE);
    }

    fn post(&self, msg: u32) {
        let hwnd = self.hwnd.load(Ordering::Acquire);
        if !hwnd.is_null() {
            unsafe { let _ = PostMessageW(Some(HWND(hwnd)), msg, WPARAM(0), LPARAM(0)); };
        }
    }
}

struct ProgressInit {
    state: Arc<ProgressState>,
    // true = 自解压安装布局，false = 下载安装 WebView2 布局
    extract: bool,
}

struct ProgressWindow {
    state: Arc<ProgressState>,
    status: HWND,
    bar: HWND,
    detail: HWND,
    percent: HWND,
    cancel: HWND,
    last_bytes: i64,
    last_tick: Option<Instant>,
}

impl ProgressWindow {
    fn apply_status(&mut self) {
        let text = self.state.text.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let marquee = self.state.marquee.load(Ordering::Acquire);
        win::set_text(self.status, &text);
        unsafe {
            let style = GetWindowLongPtrW(self.bar, GWL_STYLE) as u32;
            if marquee {
                if style & PBS_MARQUEE == 0 {
                    SetWindowLongPtrW(self.bar, GWL_STYLE, (style | PBS_MARQUEE) as isize);
                    SendMessageW(self.bar, PBM_SETMARQUEE, Some(WPARAM(1)), Some(LPARAM(30)));
                }
                win::set_text(self.detail, "");
            } else if style & PBS_MARQUEE != 0 {
                SendMessageW(self.bar, PBM_SETMARQUEE, Some(WPARAM(0)), Some(LPARAM(0)));
                SetWindowLongPtrW(self.bar, GWL_STYLE, (style & !PBS_MARQUEE) as isize);
                SendMessageW(self.bar, PBM_SETPOS, Some(WPARAM(0)), Some(LPARAM(0)));
                self.last_bytes = 0;
                self.last_tick = None;
            }
        }
        if !self.cancel.0.is_null() {
            let enabled = self.state.cancelable.load(Ordering::Acquire) && !self.state.cancel_requested.load(Ordering::Acquire);
            unsafe { let _ = EnableWindow(self.cancel, enabled); };
        }
    }

    fn refresh(&mut self) {
        if self.state.marquee.load(Ordering::Acquire) {
            return;
        }
        let total = self.state.total.load(Ordering::Acquire);
        let downloaded = self.state.downloaded.load(Ordering::Acquire);
        if total <= 0 {
            return;
        }
        let position = (downloaded * 1000 / total).clamp(0, 1000) as i32;
        unsafe { SendMessageW(self.bar, PBM_SETPOS, Some(WPARAM(position as usize)), Some(LPARAM(0))) };

        let now = Instant::now();
        let elapsed = self.last_tick.map(|tick| now.duration_since(tick)).unwrap_or(Duration::MAX);
        if elapsed < Duration::from_millis(150) {
            return;
        }
        let speed = self
            .last_tick
            .map(|_| ((downloaded - self.last_bytes) as f64 / elapsed.as_secs_f64() / 1_048_576.0).max(0.0))
            .unwrap_or(0.0);
        self.last_bytes = downloaded;
        self.last_tick = Some(now);
        if !self.detail.0.is_null() {
            win::set_text(
                self.detail,
                &format!("{:.1} MB / {:.1} MB    {:.1} MB/s", downloaded as f64 / 1_048_576.0, total as f64 / 1_048_576.0, speed),
            );
        }
        if !self.percent.0.is_null() {
            win::set_text(self.percent, &format!("{}%", position / 10));
        }
    }

    fn request_cancel(&mut self) {
        if !self.state.cancelable.load(Ordering::Acquire) || self.state.cancel_requested() {
            return;
        }
        self.state.cancel_requested.store(true, Ordering::Release);
        unsafe { let _ = EnableWindow(self.cancel, false); };
        win::set_text(self.status, "正在取消…");
    }
}

fn create_bar(parent: HWND, x: i32, y: i32, w: i32) -> HWND {
    let bar = win::create_control(PROGRESS_CLASSW, "", WINDOW_STYLE(PBS_SMOOTH), PLAIN, x, y, w, win::scale(20), parent, 0, win::font());
    unsafe { SendMessageW(bar, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(1000))) };
    bar
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn create_children(hwnd: HWND, state: Arc<ProgressState>, extract: bool) -> Box<ProgressWindow> {
    let (cw, ch) = win::client_size(hwnd);
    let font = win::font();
    let empty = HWND::default();
    let (status, bar, detail, percent, cancel) = if extract {
        // 440 × 150：状态文字、进度条、右下角百分比
        let pad = win::scale(20);
        let inner_w = cw - pad * 2;
        let status = win::create_control(w!("STATIC"), "正在安装 WhaleShell…", WINDOW_STYLE(0), PLAIN, pad, pad, inner_w, win::scale(22), hwnd, 0, font);
        let bar = create_bar(hwnd, pad, pad + win::scale(34), inner_w);
        let percent = win::create_control(w!("STATIC"), "0%", WINDOW_STYLE(SS_RIGHT), PLAIN, pad, ch - pad - win::scale(22), inner_w, win::scale(22), hwnd, 0, font);
        (status, bar, empty, percent, empty)
    } else {
        // 600 × 300：标题、说明、状态、进度条、速度、取消
        let pad = win::scale(24);
        let inner_w = cw - pad * 2;
        win::create_control(w!("STATIC"), "缺少运行环境：Microsoft Edge WebView2 运行时", WINDOW_STYLE(0), PLAIN, pad, win::scale(20), inner_w, win::scale(26), hwnd, 0, win::title_font());
        win::create_control(
            w!("STATIC"),
            "程序依靠该运行时显示网页。将自动下载微软官方在线安装器（约 2 MB），并由它下载并安装 WebView2 运行时（约 150–300 MB，取决于系统）。全程需要联网，安装时需要管理员权限。",
            WINDOW_STYLE(0),
            PLAIN,
            pad,
            win::scale(58),
            inner_w,
            win::scale(44),
            hwnd,
            0,
            font,
        );
        let status = win::create_control(w!("STATIC"), "", WINDOW_STYLE(0), PLAIN, pad, win::scale(112), inner_w, win::scale(42), hwnd, 0, font);
        let bar = create_bar(hwnd, pad, win::scale(164), inner_w);
        let detail = win::create_control(w!("STATIC"), "", WINDOW_STYLE(0), PLAIN, pad, win::scale(190), inner_w, win::scale(20), hwnd, 0, font);
        let cancel = win::create_control(w!("BUTTON"), "取消", WS_TABSTOP, PLAIN, cw - pad - win::scale(96), ch - win::scale(26) - win::scale(34), win::scale(96), win::scale(34), hwnd, ID_CANCEL, font);
        (status, bar, detail, empty, cancel)
    };
    Box::new(ProgressWindow { state, status, bar, detail, percent, cancel, last_bytes: 0, last_tick: None })
}

// 两种布局共用的窗口过程；窗口销毁时释放 ProgressWindow
#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn progress_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let init = unsafe { Box::from_raw(win::create_params(lparam) as *mut ProgressInit) };
            let state = init.state.clone();
            let mut window = unsafe { create_children(hwnd, init.state, init.extract) };
            window.apply_status();
            state.hwnd.store(hwnd.0, Ordering::Release);
            win::set_window_state(hwnd, Box::into_raw(window) as *mut c_void);
            unsafe { SetTimer(Some(hwnd), ID_TIMER, 150, None) };
            LRESULT(0)
        }
        WM_TIMER => {
            if let Some(window) = win::window_state::<ProgressWindow>(hwnd) {
                window.refresh();
            }
            LRESULT(0)
        }
        WM_APP_STATUS => {
            if let Some(window) = win::window_state::<ProgressWindow>(hwnd) {
                window.apply_status();
            }
            LRESULT(0)
        }
        // 工作线程已结束
        WM_APP_DONE => {
            unsafe { let _ = DestroyWindow(hwnd); }
            LRESULT(0)
        }
        WM_COMMAND => {
            if wparam.0 & 0xFFFF == ID_CANCEL as usize {
                if let Some(window) = win::window_state::<ProgressWindow>(hwnd) {
                    window.request_cancel();
                }
            }
            LRESULT(0)
        }
        // 关闭框等同「取消」；不可取消的阶段忽略
        WM_CLOSE => {
            if let Some(window) = win::window_state::<ProgressWindow>(hwnd) {
                window.request_cancel();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let _ = KillTimer(Some(hwnd), ID_TIMER);
                if let Some(window) = win::window_state::<ProgressWindow>(hwnd) {
                    window.state.hwnd.store(std::ptr::null_mut(), Ordering::Release);
                    drop(Box::from_raw(window as *mut ProgressWindow));
                }
            }
            win::set_window_state(hwnd, std::ptr::null_mut());
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// 显示进度窗口并运行消息循环，直到工作线程调用 ProgressState::finish
pub fn run(state: Arc<ProgressState>, extract: bool) {
    win::register_class(w!("WhaleShellProgress"), Some(progress_wndproc), Some(win::face_brush()));
    let (title, client_w, client_h) = if extract { ("WhaleShell", 440, 150) } else { ("WhaleShell — 安装运行环境", 600, 300) };
    let finished = state.finished.load(Ordering::Acquire);
    let init = Box::into_raw(Box::new(ProgressInit { state, extract }));
    let hwnd = win::create_dialog(
        w!("WhaleShellProgress"),
        title,
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
        PLAIN,
        win::scale(client_w),
        win::scale(client_h),
        init as *mut c_void,
    );
    win::show_now(hwnd);
    // 工作线程在窗口创建前就已结束
    if finished {
        unsafe { let _ = DestroyWindow(hwnd); }
    }
    win::run_modal(hwnd);
}
