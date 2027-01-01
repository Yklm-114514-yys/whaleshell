//! 自绘模态对话框（替代系统 MessageBox）：实心背景、显示时立即完整绘制，
//! 避免系统对话框在部分环境下只剩标题栏空白、要悬停才重绘。

use std::ffi::c_void;

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                DefWindowProcW, DestroyWindow, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
                IDCANCEL, IDNO, IDOK, IDYES, SW_SHOWNORMAL, WM_CLOSE, WM_COMMAND, WM_CREATE, WINDOW_EX_STYLE,
                WINDOW_STYLE, WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
                WS_VSCROLL,
            },
        },
    },
};

use crate::{deps, win};

const DIALOG_STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0);
const DIALOG_EX_STYLE: WINDOW_EX_STYLE = WS_EX_DLGMODALFRAME;
const PLAIN: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);
// STATIC 不把 & 当助记符
const SS_NOPREFIX: u32 = 0x80;

#[derive(Clone, Copy)]
pub struct NoticeButton {
    pub id: i32,
    pub label: &'static str,
}

pub fn ok(title: &str, text: &str) -> i32 {
    notice(title, text, &[NoticeButton { id: IDOK.0, label: "确定" }])
}

// 返回 true = 用户点了「确定」
pub fn ok_cancel(title: &str, text: &str) -> bool {
    notice(
        title,
        text,
        &[
            NoticeButton { id: IDOK.0, label: "确定" },
            NoticeButton { id: IDCANCEL.0, label: "取消" },
        ],
    ) == IDOK.0
}

// 返回 IDYES / IDNO / IDCANCEL
pub fn yes_no_cancel(title: &str, text: &str) -> i32 {
    notice(
        title,
        text,
        &[
            NoticeButton { id: IDYES.0, label: "是" },
            NoticeButton { id: IDNO.0, label: "否" },
            NoticeButton { id: IDCANCEL.0, label: "取消" },
        ],
    )
}

struct NoticeState {
    result: i32,
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn notice_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            win::set_window_state(hwnd, win::create_params(lparam));
            LRESULT(0)
        }
        WM_COMMAND | WM_CLOSE => {
            if let Some(state) = win::window_state::<NoticeState>(hwnd) {
                // 关闭框 / Esc 等同于「取消」
                state.result = if msg == WM_CLOSE { IDCANCEL.0 } else { (wparam.0 & 0xFFFF) as i32 };
            }
            unsafe { let _ = DestroyWindow(hwnd); };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// 通用提示框：文字按宽度自动换行，按钮靠右下；返回所点按钮的 id，直接关闭返回 IDCANCEL
pub fn notice(title: &str, text: &str, buttons: &[NoticeButton]) -> i32 {
    win::register_class(w!("WhaleShellNotice"), Some(notice_wndproc), Some(win::face_brush()));

    let work = win::work_area();
    let (border_w, border_h) = win::frame_size(0, 0, DIALOG_STYLE, DIALOG_EX_STYLE);
    let max_client_w = (work.right - work.left) * 9 / 10 - border_w;
    let max_client_h = (work.bottom - work.top) * 9 / 10 - border_h;

    let pad = win::scale(24);
    let (btn_w, btn_h, btn_gap) = (win::scale(96), win::scale(34), win::scale(8));
    let count = buttons.len() as i32;
    let btn_row_w = count * btn_w + (count - 1) * btn_gap;

    let mut text_w = win::scale(520).min(win::scale(240).max(max_client_w - pad * 2));
    let client_w = (text_w + pad * 2).max(btn_row_w + pad * 2).min(max_client_w);
    text_w = (client_w - pad * 2).max(win::scale(120));
    let text_h = win::measure_text(text, text_w, win::font()).max(win::scale(20));
    let client_h = (pad + text_h + win::scale(20) + btn_h + pad).min(max_client_h);

    let mut state = NoticeState { result: IDCANCEL.0 };
    let hwnd = win::create_dialog(
        w!("WhaleShellNotice"),
        title,
        DIALOG_STYLE,
        DIALOG_EX_STYLE,
        client_w,
        client_h,
        &mut state as *mut NoticeState as *mut c_void,
    );
    let (cw, ch) = win::client_size(hwnd);
    let text_h = (ch - pad * 2 - btn_h - win::scale(20)).max(win::scale(20));
    win::create_control(w!("STATIC"), text, WINDOW_STYLE(SS_NOPREFIX), PLAIN, pad, pad, cw - pad * 2, text_h, hwnd, 0, win::font());

    let btn_y = ch - pad - btn_h;
    let mut default_button = HWND::default();
    for (index, button) in buttons.iter().enumerate() {
        let index = index as i32;
        let bx = cw - pad - (count - index) * btn_w - (count - 1 - index) * btn_gap;
        let kind = if index == 0 { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
        let button_hwnd = win::create_control(w!("BUTTON"), button.label, WINDOW_STYLE(WS_TABSTOP.0 | kind as u32), PLAIN, bx, btn_y, btn_w, btn_h, hwnd, button.id as usize, win::font());
        if index == 0 {
            default_button = button_hwnd;
        }
    }

    win::show_now(hwnd);
    unsafe { let _ = SetFocus(Some(default_button)); }
    win::run_modal(hwnd);
    state.result
}

// ===== 条款 =====

struct ConsentState {
    accepted: bool,
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn consent_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            win::set_window_state(hwnd, win::create_params(lparam));
            LRESULT(0)
        }
        WM_COMMAND | WM_CLOSE => {
            if let Some(state) = win::window_state::<ConsentState>(hwnd) {
                state.accepted = msg == WM_COMMAND && (wparam.0 & 0xFFFF) as i32 == IDOK.0;
            }
            unsafe { let _ = DestroyWindow(hwnd); };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// 首次启动的《免责声明与法律条款》，同意返回 true；正文来自共用的 terms.txt
pub fn consent() -> bool {
    win::register_class(w!("WhaleShellConsent"), Some(consent_wndproc), Some(win::face_brush()));

    let mut state = ConsentState { accepted: false };
    let hwnd = win::create_dialog(
        w!("WhaleShellConsent"),
        "免责声明与法律条款",
        DIALOG_STYLE,
        DIALOG_EX_STYLE,
        win::scale(1000),
        win::scale(780),
        &mut state as *mut ConsentState as *mut c_void,
    );
    let (cw, ch) = win::client_size(hwnd);
    let pad = win::scale(16);
    let (btn_w, btn_h, btn_gap) = (win::scale(110), win::scale(34), win::scale(8));
    let btn_y = ch - pad - btn_h;
    let edit_y = win::scale(48);
    let edit_h = (btn_y - win::scale(16) - edit_y).max(win::scale(60));

    // 标题在上，正文占满中间（可滚动），按钮固定在右下角
    win::create_control(w!("STATIC"), "免责声明与法律条款", WINDOW_STYLE(0), PLAIN, pad, win::scale(12), cw - pad * 2, win::scale(28), hwnd, 0, win::title_font());
    let edit_style = WINDOW_STYLE(WS_TABSTOP.0 | WS_VSCROLL.0 | ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32);
    win::create_control(
        w!("EDIT"),
        &String::from_utf8_lossy(crate::app_info::TERMS),
        edit_style,
        WS_EX_CLIENTEDGE,
        pad,
        edit_y,
        cw - pad * 2,
        edit_h,
        hwnd,
        3001,
        win::font(),
    );
    let allow = win::create_control(
        w!("BUTTON"),
        "同意",
        WINDOW_STYLE(WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32),
        PLAIN,
        cw - pad - btn_w * 2 - btn_gap,
        btn_y,
        btn_w,
        btn_h,
        hwnd,
        IDOK.0 as usize,
        win::font(),
    );
    win::create_control(w!("BUTTON"), "拒绝", WS_TABSTOP, PLAIN, cw - pad - btn_w, btn_y, btn_w, btn_h, hwnd, IDCANCEL.0 as usize, win::font());

    win::show_now(hwnd);
    unsafe { let _ = SetFocus(Some(allow)); }
    win::run_modal(hwnd);
    state.accepted
}

// ===== 手动下载 =====

const ID_OPEN_OFFICIAL: usize = 2001;
const ID_OPEN_STANDALONE: usize = 2002;
const ID_OPEN_RELEASE: usize = 2003;

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn manual_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let url = match wparam.0 & 0xFFFF {
                ID_OPEN_OFFICIAL => Some(deps::WEBVIEW2_OFFICIAL_PAGE),
                ID_OPEN_STANDALONE => Some(deps::WEBVIEW2_STANDALONE_URL),
                ID_OPEN_RELEASE => Some(deps::RELEASE_URL),
                _ => None,
            };
            match url {
                Some(url) => open_url(url),
                None => unsafe { let _ = DestroyWindow(hwnd); },
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe { let _ = DestroyWindow(hwnd); };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// 交给系统默认浏览器
pub fn open_url(url: &str) {
    let url = win::to_utf16(url);
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), PCWSTR::from_raw(url.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

// 自动安装未完成时的手动下载入口
pub fn manual_links() {
    win::register_class(w!("WhaleShellManual"), Some(manual_wndproc), Some(win::face_brush()));
    let hwnd = win::create_dialog(w!("WhaleShellManual"), "手动下载运行环境", DIALOG_STYLE, DIALOG_EX_STYLE, win::scale(640), win::scale(300), std::ptr::null_mut());
    let (cw, ch) = win::client_size(hwnd);
    let (pad, btn_h) = (win::scale(24), win::scale(34));
    win::create_control(
        w!("STATIC"),
        "自动安装未完成。可点击下方按钮手动下载安装，装好后重新打开 WhaleShell。",
        WINDOW_STYLE(SS_NOPREFIX),
        PLAIN,
        pad,
        win::scale(20),
        cw - pad * 2,
        win::scale(24),
        hwnd,
        0,
        win::font(),
    );
    let rows = [
        ("① 打开微软 WebView2 官方下载页（推荐）", ID_OPEN_OFFICIAL),
        ("② 直接下载 WebView2 独立安装包（x64，约 295 MB）", ID_OPEN_STANDALONE),
        ("③ 下载自带运行时的 WhaleShell 版本（免安装）", ID_OPEN_RELEASE),
    ];
    for (index, (label, id)) in rows.into_iter().enumerate() {
        let y = win::scale(62) + index as i32 * (btn_h + win::scale(8));
        win::create_control(w!("BUTTON"), label, WS_TABSTOP, PLAIN, win::scale(40), y, win::scale(400), btn_h, hwnd, id, win::font());
    }
    let close = win::create_control(
        w!("BUTTON"),
        "关闭",
        WINDOW_STYLE(WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32),
        PLAIN,
        cw - pad - win::scale(110),
        ch - pad - btn_h,
        win::scale(110),
        btn_h,
        hwnd,
        IDCANCEL.0 as usize,
        win::font(),
    );
    win::show_now(hwnd);
    unsafe { let _ = SetFocus(Some(close)); }
    win::run_modal(hwnd);
}
