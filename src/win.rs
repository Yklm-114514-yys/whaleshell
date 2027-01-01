//! Win32 基础设施：COM / DPI 初始化、已知文件夹、本地时间，以及界面层共用的小工具
//! （字体、窗口类、模态消息循环、窗口几何）。

use std::{cell::Cell, ffi::c_void, path::PathBuf, sync::OnceLock};

use windows::{
    core::{w, GUID, PCWSTR},
    Win32::{
        Foundation::{
            ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, HINSTANCE, LPARAM, RECT, SYSTEMTIME, WPARAM,
        },
        Graphics::Gdi::{
            CreateFontW, DrawTextW, GetDC, HBRUSH, HFONT, HGDIOBJ, RedrawWindow, ReleaseDC, SelectObject,
            UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, COLOR_WINDOW, DEFAULT_CHARSET,
            DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, OUT_DEFAULT_PRECIS, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
            RDW_UPDATENOW,
        },
        System::{
            Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
            SystemInformation::GetLocalTime,
        },
        UI::{
            Controls::{InitCommonControlsEx, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX},
            HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Shell::SHGetKnownFolderPath,
            WindowsAndMessaging::{
                AdjustWindowRectEx, CreateWindowExW, DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics,
                GetWindowLongPtrW, HICON, IsDialogMessageW, IsWindow, LoadCursorW, LoadIconW, PostQuitMessage,
                RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW, ShowWindow,
                SystemParametersInfoW, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HMENU, IDC_ARROW, MSG,
                SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETFONT, WNDCLASSW, WNDPROC, WS_CHILD, WS_VISIBLE,
            },
        },
    },
};

// 全程序只有一个 UI 线程（STA）；manifest 已声明 PerMonitorV2，这里兜底再设一次
pub fn init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        });
    }
}

pub fn known_folder(id: &GUID) -> PathBuf {
    unsafe {
        match SHGetKnownFolderPath(id, Default::default(), None) {
            Ok(path) => {
                let value = path.to_string().unwrap_or_default();
                CoTaskMemFree(Some(path.0 as _));
                PathBuf::from(value)
            }
            Err(_) => PathBuf::new(),
        }
    }
}

// 本地时间 yyyy-MM-dd HH:mm:ss
pub fn now_text() -> String {
    format_system_time(unsafe { GetLocalTime() }, false)
}

// 本地时间 yyyy-MM-dd HH:mm:ss.fff，日志用
pub fn local_time_text_millis() -> String {
    format_system_time(unsafe { GetLocalTime() }, true)
}

fn format_system_time(t: SYSTEMTIME, millis: bool) -> String {
    let text = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    if millis { format!("{text}.{:03}", t.wMilliseconds) } else { text }
}

pub fn hinstance() -> HINSTANCE {
    static INSTANCE: OnceLock<usize> = OnceLock::new();
    HINSTANCE(*INSTANCE.get_or_init(|| unsafe { GetModuleHandleW(None) }.map(|m| m.0 as usize).unwrap_or_default()) as _)
}

// 应用图标：资源 1（与 resources/app.rc 一致）
pub fn app_icon() -> HICON {
    unsafe { LoadIconW(Some(hinstance()), PCWSTR(1usize as _)).unwrap_or_default() }
}

pub fn to_utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

thread_local! {
    static DPI: Cell<u32> = const { Cell::new(0) };
    static FONT: Cell<HFONT> = const { Cell::new(HFONT(std::ptr::null_mut())) };
    static TITLE_FONT: Cell<HFONT> = const { Cell::new(HFONT(std::ptr::null_mut())) };
}

// 对话框在系统 DPI 下创建，不随所在显示器变化（与原生引导一致）
pub fn dpi() -> u32 {
    DPI.with(|cell| {
        if cell.get() == 0 {
            cell.set(unsafe { GetDpiForSystem() });
        }
        cell.get()
    })
}

// 按 DPI 缩放（96 = 100%），四舍五入，等价于 MulDiv(value, dpi, 96)
pub fn scale(value: i32) -> i32 {
    ((value as i64 * dpi() as i64 + 48) / 96) as i32
}

pub fn font() -> HFONT {
    FONT.with(|cell| {
        if cell.get().0.is_null() {
            cell.set(make_font(9, 400));
        }
        cell.get()
    })
}

pub fn title_font() -> HFONT {
    TITLE_FONT.with(|cell| {
        if cell.get().0.is_null() {
            cell.set(make_font(12, 700));
        }
        cell.get()
    })
}

fn make_font_impl(point_size: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -scale_pts(point_size),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            // DEFAULT_PITCH | FF_DONTCARE
            0,
            w!("Microsoft YaHei UI"),
        )
    }
}

// 磅值转像素高度：四舍五入
fn scale_pts(point_size: i32) -> i32 {
    ((point_size as i64 * dpi() as i64 + 36) / 72) as i32
}

pub fn set_font(hwnd: HWND, font: HFONT) {
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    }
}

// 标准对话框底色画刷（COLOR_BTNFACE + 1）
pub fn face_brush() -> HBRUSH {
    HBRUSH((COLOR_BTNFACE.0 + 1) as usize as _)
}

// 窗口底色画刷（COLOR_WINDOW + 1，白色）
pub fn window_brush() -> HBRUSH {
    HBRUSH((COLOR_WINDOW.0 + 1) as usize as _)
}

pub fn make_font(point_size: i32, weight: i32) -> HFONT {
    make_font_impl(point_size, weight)
}

// 注册带应用图标的顶层窗口类；同名类已注册时静默
pub fn register_class(name: PCWSTR, wndproc: WNDPROC, background: Option<HBRUSH>) {
    let class = WNDCLASSW {
        lpfnWndProc: wndproc,
        hInstance: hinstance(),
        hIcon: app_icon(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        hbrBackground: background.unwrap_or_default(),
        lpszClassName: name,
        ..Default::default()
    };
    unsafe {
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            panic!("RegisterClassW 失败：{}", windows::core::Error::from_thread());
        }
    }
}

// 窗口关联的状态对象（GWLP_USERDATA）；只在 UI 线程访问，且必须比窗口活得久
pub fn set_window_state(hwnd: HWND, state: *mut c_void) {
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize); }
}

pub fn window_state<T>(hwnd: HWND) -> Option<&'static mut T> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut T;
    if ptr.is_null() { None } else { Some(unsafe { &mut *ptr }) }
}

// CreateWindowExW 的 lpParam 指针，在 WM_CREATE 里取
pub fn create_params(lparam: LPARAM) -> *mut c_void {
    unsafe { (*(lparam.0 as *const CREATESTRUCTW)).lpCreateParams }
}

// 嵌套消息循环直到 hwnd 被销毁；期间收到 WM_QUIT 则转交给外层循环
pub fn run_modal(hwnd: HWND) {
    let mut msg = MSG::default();
    unsafe {
        while IsWindow(Some(hwnd)).as_bool() {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                0 => {
                    PostQuitMessage(0);
                    break;
                }
                -1 => break,
                _ => {
                    if !IsDialogMessageW(hwnd, &msg).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
        }
    }
}

pub fn show_now(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn work_area() -> RECT {
    let mut rect = RECT::default();
    unsafe {
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_err()
        {
            rect = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
        }
    }
    rect
}

// 小屏 / 高 DPI 适配：宽高不超过当前屏幕工作区的 90%，居中显示
pub fn fit_to_work_area(w: &mut i32, h: &mut i32, x: &mut i32, y: &mut i32) {
    let work = work_area();
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    *w = (*w).min(work_w * 9 / 10);
    *h = (*h).min(work_h * 9 / 10);
    *x = work.left + (work_w - *w) / 2;
    *y = work.top + (work_h - *h) / 2;
}

// 按客户区尺寸求窗口外框尺寸
pub fn frame_size(client_w: i32, client_h: i32, style: WINDOW_STYLE, ex_style: WINDOW_EX_STYLE) -> (i32, i32) {
    let mut rect = RECT { left: 0, top: 0, right: client_w, bottom: client_h };
    unsafe {
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex_style);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

pub fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
    }
    (rect.right, rect.bottom)
}

// 创建顶层窗口：客户区 client_w × client_h，居中于工作区且不超过其 90%
#[allow(clippy::too_many_arguments)]
pub fn create_dialog(
    class: PCWSTR,
    title: &str,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    client_w: i32,
    client_h: i32,
    params: *mut c_void,
) -> HWND {
    let (mut w, mut h) = frame_size(client_w, client_h, style, ex_style);
    let (mut x, mut y) = (0, 0);
    fit_to_work_area(&mut w, &mut h, &mut x, &mut y);
    let title = to_utf16(title);
    expect_created(unsafe {
        CreateWindowExW(
            ex_style,
            class,
            PCWSTR::from_raw(title.as_ptr()),
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinstance()),
            Some(params as *const c_void),
        )
    })
}

// 创建可见子控件并设置字体
#[allow(clippy::too_many_arguments)]
pub fn create_control(
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: HWND,
    id: usize,
    font: HFONT,
) -> HWND {
    let text = to_utf16(text);
    let hwnd = expect_created(unsafe {
        CreateWindowExW(
            ex_style,
            class,
            PCWSTR::from_raw(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            Some(hinstance()),
            None,
        )
    });
    if !font.0.is_null() {
        set_font(hwnd, font);
    }
    hwnd
}

pub fn set_text(hwnd: HWND, text: &str) {
    let text = to_utf16(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR::from_raw(text.as_ptr()));
    }
}

fn expect_created(result: windows::core::Result<HWND>) -> HWND {
    result.unwrap_or_else(|err| panic!("CreateWindowExW 失败：{err}"))
}

// 用指定字体在给定宽度内排版所需的高度
pub fn measure_text(text: &str, width: i32, font: HFONT) -> i32 {
    let mut units = to_utf16(text);
    let mut rect = RECT { left: 0, top: 0, right: width, bottom: 0 };
    unsafe {
        let hdc = GetDC(None);
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let len = units.len() - 1;
        DrawTextW(hdc, &mut units[..len], &mut rect, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(hdc, old);
        ReleaseDC(None, hdc);
    }
    rect.bottom - rect.top
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{Win32::UI::{Shell::FOLDERID_LocalAppData, WindowsAndMessaging::WS_OVERLAPPEDWINDOW}};

    #[test]
    fn known_folder_local_app_data_exists() {
        let dir = known_folder(&FOLDERID_LocalAppData);
        assert!(dir.is_dir(), "{}", dir.display());
    }

    #[test]
    fn now_text_has_expected_shape() {
        let text = now_text();
        assert_eq!(Some(text.as_str()), crate::consent::extract_accepted_at(Some(&text)), "{text}");
        assert!(local_time_text_millis().starts_with(&text[..17]), "{}", local_time_text_millis());
    }

    #[test]
    fn frame_size_exceeds_client() {
        let (w, h) = frame_size(600, 300, WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0));
        assert!(w > 600 && h > 300, "{w}x{h}");
    }
}
