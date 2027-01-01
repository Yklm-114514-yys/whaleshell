//! 主窗口：Win32 顶层窗口 + WebView2 控制器 + 错误面板，事件处理与原版一一对应。

use std::{collections::VecDeque, ffi::c_void, path::Path, sync::mpsc};

use url::Url;
use webview2_com::{
    CoTaskMemPWSTR,
    CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler,
    NavigationStartingEventHandler,
    NewWindowRequestedEventHandler,
    ProcessFailedEventHandler,
    take_pwstr,
};
use windows::{
    core::{w, Interface, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{E_POINTER, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR},
            Gdi::{DeleteObject, HFONT, HGDIOBJ, UpdateWindow},
        },
        UI::{
            Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::{
                CreateWindowExW, CW_USEDEFAULT, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetParent,
                GetSystemMetrics, HICON, IMAGE_ICON, LoadImageW, LR_DEFAULTCOLOR, LR_SHARED, MSG, MoveWindow, PostMessageW,
                PostQuitMessage, SendMessageW, ShowWindow, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SW_HIDE, SW_SHOW,
                SW_SHOWMAXIMIZED, TranslateMessage,
                WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_MOVE, WM_SETFOCUS,
                WM_SETICON, WM_SIZE, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
            },
        },
    },
};

use crate::{
    auth_window,
    dialogs,
    logging,
    navigation::{HOME_URL, is_auth_host, is_http, is_internal_host},
    paths,
    win,
};

pub const TITLE_BAR_COLOR: i32 = 0x00FFFFFF;
pub const TITLE_BAR_TEXT_COLOR: i32 = 0x000000;
const NETWORK_ERROR_TEXT: &str = "网络异常，页面加载失败。\n请检查网络连接后点击“重试”。";
const WM_APP_INIT: u32 = WM_APP + 1;
const WM_APP_RETRY: u32 = WM_APP + 2;
const WM_APP_INIT_POPUP: u32 = WM_APP + 3;
const ID_RETRY: usize = 1001;
const ICON_BIG: usize = 1;
const ICON_SMALL: usize = 0;
const PLAIN: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);
// STATIC：水平居中、垂直居中
const SS_CENTER: u32 = 0x1;
const SS_CENTERIMAGE: u32 = 0x100;

// 标题栏固定纯白、标题文字纯黑，不随系统强调色、深浅色主题和窗口激活状态变化；
// Win10 及更早系统不支持这两个属性，调用无效即可
pub fn apply_title_bar_color(hwnd: HWND) {
    unsafe {
        let (color, text) = (TITLE_BAR_COLOR, TITLE_BAR_TEXT_COLOR);
        let size = size_of::<i32>() as u32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &color as *const i32 as *const c_void, size);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text as *const i32 as *const c_void, size);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ErrorAction {
    Reload,
    Restart,
    RetryInit,
}

struct MainWindowInit {
    browser_folder: Option<String>,
    browser_args: Option<String>,
}

struct MainWindow {
    browser_folder: Option<String>,
    // 便携验证用：附加的浏览器启动参数（如远程调试端口）
    browser_args: Option<String>,
    // 环境只创建一次，登录弹窗与主窗口共用（Cookie、localStorage 自然共享）
    environment: Option<ICoreWebView2Environment>,
    controller: Option<ICoreWebView2Controller>,
    core: Option<ICoreWebView2>,
    error_panel: HWND,
    error_action: ErrorAction,
    ready: bool,
    init_pending: bool,
    applying_icon: bool,
    suppressed_navigation_id: u64,
    // 登录弹窗请求推迟到消息循环里处理，避免在 WebView2 回调里嵌套泵消息
    pending_popups: VecDeque<(ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral)>,
}

// ===== 错误面板：白底 + 提示文字 + 「重试」 =====

struct PanelState {
    owner: HWND,
    label: HWND,
    retry: HWND,
    font: HFONT,
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn panel_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            unsafe { on_panel_create(hwnd) };
            LRESULT(0)
        }
        WM_COMMAND => {
            if wparam.0 & 0xFFFF == ID_RETRY {
                if let Some(state) = win::window_state::<PanelState>(hwnd) {
                    unsafe { let _ = PostMessageW(Some(state.owner), WM_APP_RETRY, WPARAM(0), LPARAM(0)); }
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(state) = win::window_state::<PanelState>(hwnd) {
                state.layout(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(state) = win::window_state::<PanelState>(hwnd) {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(state.font.0));
                    drop(Box::from_raw(state as *mut PanelState));
                }
            }
            win::set_window_state(hwnd, std::ptr::null_mut());
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn on_panel_create(hwnd: HWND) {
    let (client_w, client_h) = win::client_size(hwnd);
    let pad = win::scale(24);
    let font = win::make_font(11, 400);
    // 文字居中占满上方，「重试」固定在底部居中
    let label = win::create_control(
        w!("STATIC"),
        NETWORK_ERROR_TEXT,
        WINDOW_STYLE(SS_CENTER | SS_CENTERIMAGE),
        PLAIN,
        pad,
        0,
        (client_w - pad * 2).max(1),
        (client_h - win::scale(80)).max(1),
        hwnd,
        0,
        font,
    );
    let retry = win::create_control(
        w!("BUTTON"),
        "重试",
        WS_TABSTOP,
        PLAIN,
        (client_w - win::scale(120)) / 2,
        (client_h - win::scale(60)).max(0),
        win::scale(120),
        win::scale(36),
        hwnd,
        ID_RETRY,
        win::font(),
    );
    let state = Box::new(PanelState { owner: GetParent(hwnd).unwrap_or_default(), label, retry, font });
    win::set_window_state(hwnd, Box::into_raw(state) as *mut c_void);
}

impl PanelState {
    fn layout(&mut self, hwnd: HWND) {
        let (client_w, client_h) = win::client_size(hwnd);
        let pad = win::scale(24);
        unsafe {
            let _ = MoveWindow(self.label, pad, 0, (client_w - pad * 2).max(1), (client_h - win::scale(80)).max(1), true);
            let _ = MoveWindow(self.retry, (client_w - win::scale(120)) / 2, (client_h - win::scale(60)).max(0), win::scale(120), win::scale(36), true);
        }
    }
}

// ===== 主窗口 =====

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let state = || win::window_state::<MainWindow>(hwnd);
    match msg {
        WM_CREATE => {
            unsafe { on_main_create(hwnd, lparam) };
            LRESULT(0)
        }
        // WebView2 会把网页 favicon 设成窗口图标，一律拦掉，任务栏只认自己的图标
        WM_SETICON => match state().filter(|state| !state.applying_icon) {
            Some(_) => LRESULT(0),
            None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        },
        WM_SIZE => {
            if let Some(state) = state() {
                state.layout(hwnd);
            }
            LRESULT(0)
        }
        WM_MOVE => {
            if let Some(controller) = state().and_then(|state| state.controller.clone()) {
                unsafe { let _ = controller.NotifyParentWindowPositionChanged(); }
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if let Some(controller) = state().and_then(|state| state.controller.clone()) {
                unsafe { let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); }
            }
            LRESULT(0)
        }
        WM_APP_INIT => {
            init_webview(hwnd);
            LRESULT(0)
        }
        WM_APP_RETRY => {
            on_retry(hwnd);
            LRESULT(0)
        }
        WM_APP_INIT_POPUP => {
            on_init_popup(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe { let _ = DestroyWindow(hwnd); }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { on_main_destroy(hwnd) };
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn on_main_create(hwnd: HWND, lparam: LPARAM) {
    let init = Box::from_raw(win::create_params(lparam) as *mut MainWindowInit);
    let (client_w, client_h) = win::client_size(hwnd);
    let error_panel = win::create_control(
        w!("WhaleShellErrorPanel"),
        "",
        WINDOW_STYLE(WS_CLIPCHILDREN.0),
        PLAIN,
        0,
        0,
        client_w,
        client_h,
        hwnd,
        0,
        HFONT(std::ptr::null_mut()),
    );
    let _ = ShowWindow(error_panel, SW_HIDE);
    let state = Box::new(MainWindow {
        browser_folder: init.browser_folder,
        browser_args: init.browser_args,
        environment: None,
        controller: None,
        core: None,
        error_panel,
        error_action: ErrorAction::Reload,
        ready: false,
        init_pending: false,
        applying_icon: false,
        suppressed_navigation_id: 0,
        pending_popups: VecDeque::new(),
    });
    win::set_window_state(hwnd, Box::into_raw(state) as *mut c_void);
    let state = win::window_state::<MainWindow>(hwnd).unwrap();
    state.apply_icon(hwnd);
    apply_title_bar_color(hwnd);
    let _ = PostMessageW(Some(hwnd), WM_APP_INIT, WPARAM(0), LPARAM(0));
}

// 关闭时先关 WebView2（释放浏览器进程），再释放状态
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn on_main_destroy(hwnd: HWND) {
    if let Some(state) = win::window_state::<MainWindow>(hwnd) {
        if let Some(controller) = state.controller.take() {
            let _ = controller.Close();
        }
        drop(Box::from_raw(state as *mut MainWindow));
    }
    win::set_window_state(hwnd, std::ptr::null_mut());
}

impl MainWindow {
    fn layout(&mut self, hwnd: HWND) {
        let (w, h) = win::client_size(hwnd);
        unsafe {
            let _ = MoveWindow(self.error_panel, 0, 0, w, h, true);
            if let Some(controller) = &self.controller {
                let _ = controller.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h });
            }
        }
    }

    fn apply_icon(&mut self, hwnd: HWND) {
        self.applying_icon = true;
        unsafe {
            let (big, small) = (icon_size(SM_CXICON, SM_CYICON), icon_size(SM_CXSMICON, SM_CYSMICON));
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG)), Some(LPARAM(load_icon(big.0, big.1).0 as isize)));
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL)), Some(LPARAM(load_icon(small.0, small.1).0 as isize)));
        }
        self.applying_icon = false;
    }

    fn show_error(&mut self, message: &str, action: ErrorAction) {
        self.error_action = action;
        if let Some(panel) = win::window_state::<PanelState>(self.error_panel) {
            win::set_text(panel.label, message);
            unsafe { let _ = EnableWindow(panel.retry, true); }
        }
        unsafe {
            let _ = ShowWindow(self.error_panel, SW_SHOW);
            if let Some(controller) = &self.controller {
                let _ = controller.SetIsVisible(false);
            }
        }
    }

    fn hide_error(&mut self) {
        unsafe {
            let _ = ShowWindow(self.error_panel, SW_HIDE);
            if let Some(controller) = &self.controller {
                let _ = controller.SetIsVisible(true);
            }
        }
    }
}

fn icon_size(width: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX, height: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX) -> (i32, i32) {
    unsafe { (GetSystemMetrics(width), GetSystemMetrics(height)) }
}

// 应用图标：资源 1，LR_SHARED 让系统缓存、无需销毁
fn load_icon(width: i32, height: i32) -> HICON {
    let handle = unsafe { LoadImageW(Some(win::hinstance()), PCWSTR(1usize as _), IMAGE_ICON, width, height, LR_SHARED | LR_DEFAULTCOLOR) };
    HICON(handle.unwrap_or_default().0)
}

// 登录弹窗复用主窗口的 WebView2 环境
pub(crate) fn environment(hwnd: HWND) -> Option<ICoreWebView2Environment> {
    win::window_state::<MainWindow>(hwnd).and_then(|state| state.environment.clone())
}

// 创建主窗口并运行消息循环，直到用户关闭
pub fn run(browser_folder: Option<String>, browser_args: Option<String>) {
    win::register_class(w!("WhaleShellMain"), Some(main_wndproc), Some(win::window_brush()));
    win::register_class(w!("WhaleShellErrorPanel"), Some(panel_wndproc), Some(win::window_brush()));
    let init = Box::into_raw(Box::new(MainWindowInit { browser_folder, browser_args }));
    let (w, h) = (win::scale(1280), win::scale(860));
    let hwnd = unsafe {
        CreateWindowExW(
            PLAIN,
            w!("WhaleShellMain"),
            w!("WhaleShell"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            w,
            h,
            None,
            None,
            Some(win::hinstance()),
            Some(init as *const c_void),
        )
    }
    .unwrap_or_else(|err| panic!("创建主窗口失败：{err}"));
    unsafe {
        // 启动即最大化
        let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        let _ = UpdateWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ===== WebView2 初始化 =====

fn init_webview(hwnd: HWND) {
    let Some(state) = win::window_state::<MainWindow>(hwnd) else { return };
    if state.init_pending || state.ready {
        return;
    }
    state.init_pending = true;
    let result = try_init(hwnd);
    let Some(state) = win::window_state::<MainWindow>(hwnd) else { return };
    state.init_pending = false;
    if let Err(message) = result {
        logging::write(&format!("WebView2 初始化失败：\r\n{message}"));
        let action = if state.ready { ErrorAction::Reload } else { ErrorAction::RetryInit };
        let kind = if state.ready { "页面加载失败" } else { "WebView2 初始化失败" };
        state.show_error(&format!("{kind}：\n{message}\n\n点击“重试”重新加载，或重启程序。"), action);
    }
}

fn try_init(hwnd: HWND) -> Result<(), String> {
    let (browser_folder, browser_args, environment) = {
        let state = win::window_state::<MainWindow>(hwnd).ok_or("主窗口状态丢失。")?;
        (state.browser_folder.clone(), state.browser_args.clone(), state.environment.clone())
    };
    let environment = match environment {
        Some(environment) => environment,
        None => create_environment(browser_folder.as_deref(), &paths::resolve_data_dir(), browser_args.as_deref())?,
    };
    let controller = create_controller(hwnd, &environment)?;
    let core = unsafe { controller.CoreWebView2() }.map_err(|err| err.to_string())?;
    disable_browser_chrome(&core)?;
    attach_events(hwnd, &core).map_err(|err| err.to_string())?;
    {
        let state = win::window_state::<MainWindow>(hwnd).ok_or("主窗口状态丢失。")?;
        state.environment = Some(environment);
        state.controller = Some(controller);
        state.core = Some(core.clone());
        state.ready = true;
    }
    // 每次启动固定回到 chat.deepseek.com
    navigate(&core, HOME_URL).map_err(|err| err.to_string())
}

fn create_environment(
    browser_folder: Option<&str>,
    data_dir: &Path,
    browser_args: Option<&str>,
) -> Result<ICoreWebView2Environment, String> {
    let folder = browser_folder.map(win::to_utf16);
    let folder = folder.as_ref().map(|units| PCWSTR::from_raw(units.as_ptr())).unwrap_or(PCWSTR::null());
    let data = win::to_utf16(&data_dir.to_string_lossy());
    let mut options: Option<ICoreWebView2EnvironmentOptions> = None;
    if let Some(args) = browser_args {
        let value = CoreWebView2EnvironmentOptions::default();
        unsafe { value.set_additional_browser_arguments(args.to_owned()); }
        options = Some(value.into());
    }
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(folder, PCWSTR::from_raw(data.as_ptr()), options.as_ref(), &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        // 完成回调只能返回 Result<()>，环境对象经 channel 带回
        Box::new(move |error_code, environment| {
            error_code?;
            tx.send(environment.ok_or_else(|| windows::core::Error::from(E_POINTER)))
                .expect("send over mpsc channel");
            Ok(())
        }),
    )
    .map_err(com_error)?;
    rx.recv().map_err(|_| "WebView2 环境回调丢失。".to_owned())?.map_err(|err| err.to_string())
}

fn create_controller(hwnd: HWND, environment: &ICoreWebView2Environment) -> Result<ICoreWebView2Controller, String> {
    let environment = environment.clone();
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe { environment.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError) }),
        Box::new(move |error_code, controller| {
            error_code?;
            tx.send(controller.ok_or_else(|| windows::core::Error::from(E_POINTER))).expect("send over mpsc channel");
            Ok(())
        }),
    )
    .map_err(com_error)?;
    let controller = rx.recv().map_err(|_| "WebView2 控制器回调丢失。".to_owned())?.map_err(|err| err.to_string())?;
    let (w, h) = win::client_size(hwnd);
    unsafe {
        controller.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }).map_err(|err| err.to_string())?;
        controller.SetIsVisible(true).map_err(|err| err.to_string())?;
    }
    Ok(controller)
}

// 无菜单、无地址栏、无开发者工具，用户不能自行输入网址
pub(crate) fn disable_browser_chrome(core: &ICoreWebView2) -> Result<(), String> {
    let settings = unsafe { core.Settings() }.map_err(|err| err.to_string())?;
    unsafe {
        settings.SetAreDefaultContextMenusEnabled(false).map_err(|err| err.to_string())?;
        settings.SetAreDevToolsEnabled(false).map_err(|err| err.to_string())?;
        settings.SetIsStatusBarEnabled(false).map_err(|err| err.to_string())?;
    }
    Ok(())
}

pub(crate) fn navigate(core: &ICoreWebView2, url: &str) -> windows::core::Result<()> {
    let wide = CoTaskMemPWSTR::from(url);
    unsafe { core.Navigate(*wide.as_ref().as_pcwstr()) }
}

pub(crate) fn com_error(err: webview2_com::Error) -> String {
    match err {
        webview2_com::Error::WindowsError(err) => err.to_string(),
        other => format!("{other:?}"),
    }
}

fn attach_events(hwnd: HWND, core: &ICoreWebView2) -> windows::core::Result<()> {
    let process_failed = ProcessFailedEventHandler::create(Box::new(move |_, args| unsafe {
        let Some((args, state)) = args.zip(win::window_state::<MainWindow>(hwnd)) else { return Ok(()) };
        let (mut kind, mut reason, mut exit_code) =
            (COREWEBVIEW2_PROCESS_FAILED_KIND(0), COREWEBVIEW2_PROCESS_FAILED_REASON(0), 0i32);
        args.ProcessFailedKind(&mut kind)?;
        if let Ok(args) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
            let _ = args.Reason(&mut reason);
            let _ = args.ExitCode(&mut exit_code);
        }
        logging::write(&format!("WebView2 进程失败：kind={kind:?}，reason={reason:?}，exitCode={exit_code}"));
        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
            state.show_error("浏览器进程异常退出，请点击“重试”重新启动程序。", ErrorAction::Restart);
        } else {
            state.show_error("页面渲染进程异常退出，请点击“重试”重新加载。", ErrorAction::Reload);
        }
        Ok(())
    }));

    // 仅 deepseek.com 及其子域在窗口内打开，其余链接（含第三方登录、验证码）交给系统默认浏览器
    let navigation_starting = NavigationStartingEventHandler::create(Box::new(move |_, args| unsafe {
        let Some((args, state)) = args.zip(win::window_state::<MainWindow>(hwnd)) else { return Ok(()) };
        let (mut raw, mut navigation_id) = (PWSTR::null(), 0u64);
        args.Uri(&mut raw)?;
        let Ok(uri) = Url::parse(&take_pwstr(raw)) else { return Ok(()) };
        let external = if is_http(&uri) { !is_internal_host(&uri) } else { matches!(uri.scheme(), "mailto" | "tel") };
        if !external {
            return Ok(());
        }
        args.NavigationId(&mut navigation_id)?;
        state.suppressed_navigation_id = navigation_id;
        args.SetCancel(true)?;
        dialogs::open_url(&uri.to_string());
        Ok(())
    }));

    let navigation_completed = NavigationCompletedEventHandler::create(Box::new(move |sender, args| unsafe {
        let Some((args, state)) = args.zip(win::window_state::<MainWindow>(hwnd)) else { return Ok(()) };
        state.apply_icon(hwnd);
        let (mut navigation_id, mut success, mut status, mut http, mut raw_source) =
            (0u64, BOOL(0), COREWEBVIEW2_WEB_ERROR_STATUS(0), 0i32, PWSTR::null());
        args.NavigationId(&mut navigation_id)?;
        if state.suppressed_navigation_id != 0 && navigation_id == state.suppressed_navigation_id {
            state.suppressed_navigation_id = 0;
            state.hide_error();
            return Ok(());
        }
        args.IsSuccess(&mut success)?;
        let source = sender
            .as_ref()
            .and_then(|core| core.Source(&mut raw_source).ok())
            .map(|_| take_pwstr(raw_source))
            .unwrap_or_default();
        if !success.as_bool() && Url::parse(&source).is_ok_and(|uri| is_internal_host(&uri)) {
            args.WebErrorStatus(&mut status)?;
            if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                let _ = args.HttpStatusCode(&mut http);
            }
            let target = Url::parse(&source).map(|uri| describe_uri(&uri)).unwrap_or_else(|_| "(无效地址)".to_owned());
            logging::write(&format!(
                "页面加载失败：status={status:?}，http={http}，navigationId={navigation_id}，target={target}"
            ));
            state.show_error(NETWORK_ERROR_TEXT, ErrorAction::Reload);
        } else {
            state.hide_error();
        }
        Ok(())
    }));

    // 站内链接在当前窗口跳转；登录认证弹窗在内部窗口完成并共享会话；其余站外交给系统默认浏览器
    let new_window_requested = NewWindowRequestedEventHandler::create(Box::new(move |sender, args| unsafe {
        let Some((args, state)) = args.zip(win::window_state::<MainWindow>(hwnd)) else { return Ok(()) };
        let mut raw = PWSTR::null();
        args.Uri(&mut raw)?;
        let Ok(uri) = Url::parse(&take_pwstr(raw)) else {
            args.SetHandled(true)?;
            return Ok(());
        };
        if is_http(&uri) && is_auth_host(&uri) {
            let deferral = args.GetDeferral()?;
            state.pending_popups.push_back((args, deferral));
            let _ = PostMessageW(Some(hwnd), WM_APP_INIT_POPUP, WPARAM(0), LPARAM(0));
            return Ok(());
        }
        args.SetHandled(true)?;
        if is_http(&uri) && is_internal_host(&uri) {
            if let Some(core) = &sender {
                navigate(core, &uri.to_string())?;
            }
        } else if is_http(&uri) || matches!(uri.scheme(), "mailto" | "tel") {
            dialogs::open_url(&uri.to_string());
        }
        Ok(())
    }));

    let mut token = 0i64;
    unsafe {
        core.add_ProcessFailed(&process_failed, &mut token)?;
        core.add_NavigationStarting(&navigation_starting, &mut token)?;
        core.add_NavigationCompleted(&navigation_completed, &mut token)?;
        core.add_NewWindowRequested(&new_window_requested, &mut token)?;
    }
    Ok(())
}

// ===== 重试与登录弹窗 =====

fn on_retry(hwnd: HWND) {
    let Some(state) = win::window_state::<MainWindow>(hwnd) else { return };
    let action = state.error_action;
    if let Some(panel) = win::window_state::<PanelState>(state.error_panel) {
        unsafe { let _ = EnableWindow(panel.retry, false); }
    }
    match action {
        ErrorAction::Restart => {
            crate::app::release_single_instance();
            match crate::shell::launch(&paths::exe_path(), &paths::exe_dir()) {
                Ok(()) => unsafe {
                    state.hide_error();
                    let _ = DestroyWindow(hwnd);
                },
                Err(message) => {
                    logging::write(&format!("重启程序失败：{message}"));
                    state.show_error(&format!("重启程序失败：\n{message}\n\n请关闭程序后重新打开。"), ErrorAction::Restart);
                }
            }
        }
        ErrorAction::RetryInit => {
            state.hide_error();
            init_webview(hwnd);
        }
        ErrorAction::Reload => {
            state.hide_error();
            let reloaded = state.core.as_ref().map(|core| unsafe { core.Reload() });
            match reloaded {
                Some(Ok(())) => {}
                Some(Err(err)) => {
                    logging::write(&format!("页面重新加载失败：{err}"));
                    if let Some(state) = win::window_state::<MainWindow>(hwnd) {
                        state.show_error(NETWORK_ERROR_TEXT, ErrorAction::Reload);
                    }
                }
                None => {
                    if let Some(state) = win::window_state::<MainWindow>(hwnd) {
                        state.show_error(NETWORK_ERROR_TEXT, ErrorAction::Reload);
                    }
                }
            }
        }
    }
}

fn on_init_popup(hwnd: HWND) {
    let pending = win::window_state::<MainWindow>(hwnd).and_then(|state| state.pending_popups.pop_front());
    let Some((args, deferral)) = pending else { return };
    let mut raw = PWSTR::null();
    let uri = unsafe { args.Uri(&mut raw) }.ok().and_then(|_| Url::parse(&take_pwstr(raw)).ok());
    let outcome = uri.ok_or_else(|| "登录窗口地址无效。".to_owned()).and_then(|uri| auth_window::open(hwnd, &uri));
    match &outcome {
        Ok(core) => unsafe {
            let _ = args.SetNewWindow(core);
        },
        Err(message) => logging::write(&format!("登录窗口创建失败：{message}")),
    }
    unsafe {
        let _ = args.SetHandled(true);
        let _ = deferral.Complete();
    }
    if win::window_state::<MainWindow>(hwnd).is_some_and(|state| !state.pending_popups.is_empty()) {
        unsafe { let _ = PostMessageW(Some(hwnd), WM_APP_INIT_POPUP, WPARAM(0), LPARAM(0)); }
    }
}

// scheme://host[:port]，默认端口省略（与 .NET Uri.IsDefaultPort 一致）
fn describe_uri(uri: &Url) -> String {
    match (uri.scheme(), uri.host_str(), uri.port()) {
        (scheme, Some(host), port) => format!("{scheme}://{host}{}", port.map(|port| format!(":{port}")).unwrap_or_default()),
        _ => "(无效地址)".to_owned(),
    }
}
