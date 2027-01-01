//! 登录认证弹窗：与主窗口共用同一个 WebView2 环境，Cookie、localStorage 自然共享。

use std::ffi::c_void;

use url::Url;
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler,
    Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler,
    NewWindowRequestedEventHandler,
    WindowCloseRequestedEventHandler,
    take_pwstr,
};
use windows::{
    core::{w, BOOL, PWSTR},
    Win32::{
        Foundation::{E_POINTER, HWND, LPARAM, LRESULT, RECT, WPARAM},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, PostMessageW, ShowWindow, SW_SHOWNORMAL, WINDOW_EX_STYLE,
            WM_CLOSE, WM_CREATE, WM_DESTROY, WM_MOVE, WM_SETFOCUS,
            WM_SETICON, WM_SIZE, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU,
        },
    },
};

use crate::{navigation::is_http, window, win};

struct AuthWindow {
    controller: Option<ICoreWebView2Controller>,
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn auth_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let state = || win::window_state::<AuthWindow>(hwnd);
    match msg {
        WM_CREATE => {
            win::set_window_state(hwnd, win::create_params(lparam));
            window::apply_title_bar_color(hwnd);
            LRESULT(0)
        }
        // 与主窗口一样，不让网页 favicon 顶掉应用图标
        WM_SETICON => LRESULT(0),
        WM_SIZE => {
            if let Some(controller) = state().and_then(|state| state.controller.clone()) {
                let (w, h) = win::client_size(hwnd);
                unsafe { let _ = controller.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }); }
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
        WM_CLOSE => {
            unsafe { let _ = DestroyWindow(hwnd); }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(state) = state() {
                if let Some(controller) = state.controller.take() {
                    unsafe { let _ = controller.Close(); }
                }
                unsafe { drop(Box::from_raw(state as *mut AuthWindow)) };
            }
            win::set_window_state(hwnd, std::ptr::null_mut());
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// 为 owner 创建登录弹窗并初始化 WebView2；返回的 CoreWebView2 交给 NewWindowRequested，
// 之后目标登录页会在弹窗里加载。失败时弹窗已销毁。
pub fn open(owner: HWND, _uri: &Url) -> Result<ICoreWebView2, String> {
    win::register_class(w!("WhaleShellAuth"), Some(auth_wndproc), Some(win::window_brush()));
    let environment = window::environment(owner).ok_or_else(|| "WebView2 环境未就绪。".to_owned())?;
    let hwnd = create_window(owner)?;
    match init(hwnd, &environment) {
        Ok(core) => Ok(core),
        Err(message) => {
            unsafe { let _ = DestroyWindow(hwnd); }
            Err(message)
        }
    }
}

// 560 × 780，不超过工作区 90%，居中于主窗口；owned 窗口不出现在任务栏
fn create_window(owner: HWND) -> Result<HWND, String> {
    let work = win::work_area();
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    let client_w = win::scale(560).min(win::scale(360).max(work_w * 9 / 10));
    let client_h = win::scale(780).min(win::scale(480).max(work_h * 9 / 10));
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let (mut w, mut h) = win::frame_size(client_w, client_h, style, WINDOW_EX_STYLE(0));
    let mut owner_rect = RECT::default();
    unsafe { GetWindowRect(owner, &mut owner_rect) }.map_err(|err| err.to_string())?;
    let mut x = owner_rect.left + (owner_rect.right - owner_rect.left - w) / 2;
    let mut y = owner_rect.top + (owner_rect.bottom - owner_rect.top - h) / 2;
    win::fit_to_work_area(&mut w, &mut h, &mut x, &mut y);

    let state = Box::into_raw(Box::new(AuthWindow { controller: None }));
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("WhaleShellAuth"),
            w!("登录"),
            style,
            x,
            y,
            w,
            h,
            Some(owner),
            None,
            Some(win::hinstance()),
            Some(state as *const c_void),
        )
    };
    created.map_err(|err| {
        unsafe { drop(Box::from_raw(state)) };
        err.to_string()
    })
}

fn init(hwnd: HWND, environment: &ICoreWebView2Environment) -> Result<ICoreWebView2, String> {
    let environment = environment.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe { environment.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError) }),
        Box::new(move |error_code, controller| {
            error_code?;
            tx.send(controller.ok_or_else(|| windows::core::Error::from(E_POINTER))).expect("send over mpsc channel");
            Ok(())
        }),
    )
    .map_err(window::com_error)?;
    let controller = rx.recv().map_err(|_| "WebView2 控制器回调丢失。".to_owned())?.map_err(|err| err.to_string())?;
    let core = unsafe { controller.CoreWebView2() }.map_err(|err| err.to_string())?;
    window::disable_browser_chrome(&core)?;
    attach_events(hwnd, &core).map_err(|err| err.to_string())?;
    let (w, h) = win::client_size(hwnd);
    unsafe {
        controller.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }).map_err(|err| err.to_string())?;
        controller.SetIsVisible(true).map_err(|err| err.to_string())?;
    }
    win::window_state::<AuthWindow>(hwnd).ok_or_else(|| "弹窗状态丢失。".to_owned())?.controller = Some(controller);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOWNORMAL); }
    Ok(core)
}

fn attach_events(hwnd: HWND, core: &ICoreWebView2) -> windows::core::Result<()> {
    // 认证页调用 window.close() 时（登录完成或用户取消），关掉弹窗
    let close_requested = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        Ok(())
    }));

    // 登录回跳站内时自动关闭，避免留下已登录的认证页
    let navigation_completed = NavigationCompletedEventHandler::create(Box::new(move |sender, args| unsafe {
        let Some(args) = args else { return Ok(()) };
        let (mut success, mut raw) = (BOOL(0), PWSTR::null());
        let internal = args.IsSuccess(&mut success).is_ok()
            && success.as_bool()
            && sender.as_ref().is_some_and(|core| core.Source(&mut raw).is_ok())
            && Url::parse(&take_pwstr(raw)).is_ok_and(|uri| crate::navigation::is_internal_host(&uri));
        if internal {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }));

    // 弹窗里再开弹窗的流程，一律在当前弹窗内跳转
    let new_window_requested = NewWindowRequestedEventHandler::create(Box::new(move |sender, args| unsafe {
        let Some(args) = args else { return Ok(()) };
        args.SetHandled(true)?;
        let mut raw = PWSTR::null();
        args.Uri(&mut raw)?;
        if let Ok(uri) = Url::parse(&take_pwstr(raw))
            && is_http(&uri)
            && let Some(core) = &sender
        {
            window::navigate(core, &uri.to_string())?;
        }
        Ok(())
    }));

    let mut token = 0i64;
    unsafe {
        core.add_WindowCloseRequested(&close_requested, &mut token)?;
        core.add_NavigationCompleted(&navigation_completed, &mut token)?;
        core.add_NewWindowRequested(&new_window_requested, &mut token)?;
    }
    Ok(())
}
