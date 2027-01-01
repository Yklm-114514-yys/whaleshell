//! 标题栏颜色：窗口激活与未激活时都保持纯白、文字纯黑。
//! DWM 不支持读回标题栏颜色，只能把窗口渲染成位图后采样标题栏中部（避开左侧标题和右侧按钮）。

use std::{ffi::c_void, thread, time::Duration};

use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
            SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ, SRCCOPY,
        },
        System::LibraryLoader::GetModuleHandleW,
        System::SystemInformation::OSVERSIONINFOW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics, GetWindowRect,
            PeekMessageW, PM_REMOVE, RegisterClassW, SetForegroundWindow, ShowWindow, SM_CXSCREEN, SM_CYSCREEN,
            SW_SHOW, TranslateMessage, WNDCLASSW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
        },
    },
};

use whaleshell::window::{TITLE_BAR_COLOR, TITLE_BAR_TEXT_COLOR, apply_title_bar_color};

// windows crate 把 PrintWindow / RtlGetVersion 放在很少用到的 feature 下，这里直接声明。
// RtlGetVersion 不受 manifest 兼容性设置影响，GetVersionExW 没有 manifest 时只会报 6.2。
#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
}

const PW_RENDERFULLCONTENT: u32 = 2;

unsafe extern "system" fn test_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[test]
fn title_bar_color_is_pure_white_and_text_is_black() {
    assert_eq!(0x00FFFFFF, TITLE_BAR_COLOR);
    assert_eq!(0x000000, TITLE_BAR_TEXT_COLOR);
}

#[test]
fn apply_title_bar_color_active_or_inactive_caption_stays_pure_white() {
    if build_number() < 22000 {
        // DWMWA_CAPTION_COLOR 需要 Windows 11
        eprintln!("skipped: DWMWA_CAPTION_COLOR 需要 Windows 11");
        return;
    }
    let samples = unsafe { run_scenario() };
    assert_eq!(6, samples.len());
    for color in samples {
        assert_eq!(0x00FFFFFF, color, "标题栏采样不是纯白");
    }
}

// 两个小窗口放在屏幕右下角并置顶：PrintWindow 对被遮挡的窗口会读到遮挡物内容；
// 先后把焦点给主窗口和另一个窗口，各采样一次（激活 / 未激活）
unsafe fn run_scenario() -> Vec<u32> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(test_wndproc),
        hInstance: instance(),
        lpszClassName: w!("WhaleShellTitleBarTest"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };

    let (cx, cy) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let form = create(cx - 540, cy - 180, 520, 160);
    let other = create(cx - 860, cy - 180, 300, 120);
    apply_title_bar_color(form);

    unsafe {
        let _ = ShowWindow(other, SW_SHOW);
        let _ = UpdateWindow(other);
        let _ = ShowWindow(form, SW_SHOW);
        let _ = UpdateWindow(form);
        let _ = SetForegroundWindow(form);
    }
    pump();
    let mut samples = unsafe { sample_caption(form) };

    unsafe { let _ = SetForegroundWindow(other); }
    pump();
    samples.extend(unsafe { sample_caption(form) });

    unsafe {
        let _ = DestroyWindow(form);
        let _ = DestroyWindow(other);
    }
    samples
}

fn create(x: i32, y: i32, width: i32, height: i32) -> HWND {
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            w!("WhaleShellTitleBarTest"),
            w!("WhaleShell"),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance()),
            None,
        )
    }
    .expect("CreateWindowExW")
}

fn instance() -> windows::Win32::Foundation::HINSTANCE {
    unsafe { GetModuleHandleW(None) }.map(|module| windows::Win32::Foundation::HINSTANCE(module.0)).unwrap_or_default()
}

fn pump() {
    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    for _ in 0..20 {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
}

// 取标题栏 y = 15 处 30% / 40% / 50% 宽度位置的像素
unsafe fn sample_caption(hwnd: HWND) -> Vec<u32> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.unwrap();
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);

    unsafe {
        let screen_dc = GetDC(None);
        let memory_dc = CreateCompatibleDC(Some(screen_dc));
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        let previous = SelectObject(memory_dc, HGDIOBJ(bitmap.0));
        // 先把屏幕内容复制进来，再让窗口完整绘制
        let _ = BitBlt(memory_dc, 0, 0, width, height, Some(screen_dc), 0, 0, SRCCOPY);
        assert_ne!(0, PrintWindow(hwnd, memory_dc, PW_RENDERFULLCONTENT), "PrintWindow 失败");

        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB.0;
        let mut pixels = vec![0u32; (width * height) as usize];
        GetDIBits(memory_dc, bitmap, 0, height as u32, Some(pixels.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS);

        SelectObject(memory_dc, previous);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(memory_dc);
        ReleaseDC(None, screen_dc);

        [0.3, 0.4, 0.5]
            .map(|ratio| pixels[15 * width as usize + (width as f64 * ratio) as usize] & 0x00FF_FFFF)
            .to_vec()
    }
}

fn build_number() -> u32 {
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
    (unsafe { RtlGetVersion(&mut info) } == 0).then_some(info.dwBuildNumber).unwrap_or(0)
}
