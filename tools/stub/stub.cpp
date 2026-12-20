#define WIN32_LEAN_AND_MEAN
#include "core.h"
#include "version.h"
#include "terms.h"

#ifndef APP_VERSION_FULL
#define APP_VERSION_FULL APP_VERSION
#endif

#ifdef OVERLAY_PAYLOAD
#include "payload.h"
#endif

#include <windows.h>
#include <commctrl.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <shellapi.h>

#include <algorithm>
#include <atomic>
#include <cstdlib>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#pragma comment(lib, "comctl32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "user32.lib")
#pragma comment(lib, "gdi32.lib")

#ifndef APP_VERSION
#define APP_VERSION L"0.0.0"
#endif

#define RES_APP_ID 102
#define WM_APP_STATUS (WM_APP + 1)
#define WM_APP_DONE (WM_APP + 2)
#define WM_APP_PHASE (WM_APP + 3)
#define ID_TIMER 1
#define ID_CANCEL 1001
#define ID_MANUAL_OPEN 2001
#define ID_MANUAL_RELEASE 2002
#define ID_MANUAL_CLOSE 2003
#define ID_TERMS_VIEW 3001

enum DoneKind { DONE_OK = 1, DONE_FAILED = 2, DONE_CANCELLED = 3, DONE_RECHECK = 4 };

static const wchar_t* kDotNetOfficialPage = L"https://dotnet.microsoft.com/zh-cn/download/dotnet/11.0";
static const wchar_t* kReleasePage = L"https://github.com/Yklm-114514-yys/whaleshell/releases/latest";
static const wchar_t* kInstallConfirm =
    L"缺少运行环境：Microsoft .NET Desktop Runtime 11（x64）。\n\n"
    L"点击“确定”后，程序将联网从微软官方服务器下载官方安装包（通常约 60 MB），并静默安装。\n"
    L"安装包会校验 SHA512 与数字签名；安装需要管理员权限，可能弹出“用户账户控制”窗口。\n\n"
    L"点击“取消”将退出程序，不下载、不安装任何内容。";

static HWND g_hwnd = nullptr;
static HWND g_title = nullptr;
static HWND g_body = nullptr;
static HWND g_status = nullptr;
static HWND g_detail = nullptr;
static HWND g_progress = nullptr;
static HWND g_cancel = nullptr;
static HFONT g_font = nullptr;
static HFONT g_fontTitle = nullptr;
static UINT g_dpi = 96;
static bool g_installSucceeded = false;
static bool g_termsAccepted = false;

static std::mutex g_statusMutex;
static std::wstring g_statusText;
static std::atomic<bool> g_statusMarquee{ true };
static std::mutex g_urlMutex;
static std::wstring g_lastInstallerUrl;

static DownloadControl g_dl;
static std::atomic<int> g_phase{ 0 };
static std::atomic<bool> g_workerRunning{ false };
static std::wstring g_doneError;
static long long g_lastBytes = 0;
static ULONGLONG g_lastTick = 0;

static int S(int value) { return MulDiv(value, (int)g_dpi, 96); }

static void SetStatus(const std::wstring& text, bool marquee) {
    {
        std::lock_guard<std::mutex> lock(g_statusMutex);
        g_statusText = text;
        g_statusMarquee.store(marquee);
    }
    if (g_hwnd) PostMessageW(g_hwnd, WM_APP_STATUS, 0, 0);
}

static void Finish(int kind, const std::wstring& error = L"") {
    if (kind != DONE_OK && kind != DONE_CANCELLED) g_doneError = error;
    g_phase.store(0);
    if (g_hwnd) PostMessageW(g_hwnd, WM_APP_DONE, (WPARAM)kind, 0);
}

static void RunAttempt() {
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    g_dl.downloaded.store(0);
    g_dl.total.store(0);
    g_dl.cancel.store(false);

    SetStatus(L"正在获取 Microsoft .NET 11（x64）官方下载信息…", true);
    std::wstring url, sha512, version, error;
    if (!FetchDotNetRuntimeInfo(url, sha512, version, error)) {
        Finish(DONE_FAILED, error.empty() ? L"无法获取官方下载信息。" : error);
        CoUninitialize();
        return;
    }
    {
        std::lock_guard<std::mutex> lock(g_urlMutex);
        g_lastInstallerUrl = url;
    }
    SetStatus(L"正在连接下载服务器…", true);
    long long total = 0;
    bool rangeSupported = false;
    if (!HttpProbe(url, total, rangeSupported, error)) {
        Finish(DONE_FAILED, error);
        CoUninitialize();
        return;
    }
    g_dl.total.store(total);
    if (version.empty()) version = L"11";
    {
        std::lock_guard<std::mutex> lock(g_statusMutex);
        g_statusText = L"正在下载 Microsoft .NET Desktop Runtime " + version + L"（x64）官方安装包…";
        g_statusMarquee.store(false);
    }
    if (g_hwnd) PostMessageW(g_hwnd, WM_APP_STATUS, 0, 0);

    std::wstring file;
    if (!DownloadFile(url, total, rangeSupported, g_dl, file, error)) {
        if (g_dl.cancel.load()) Finish(DONE_CANCELLED);
        else Finish(DONE_FAILED, error);
        CoUninitialize();
        return;
    }

    SetStatus(L"正在校验安装包（SHA512 + 数字签名）…", true);
    if (!VerifySha512(file, sha512, error) || !VerifyAuthenticode(file, error)) {
        DeleteDownloadFile(file);
        Finish(DONE_FAILED, L"安装包校验失败：" + error);
        CoUninitialize();
        return;
    }

    g_phase.store(2);
    if (g_hwnd) PostMessageW(g_hwnd, WM_APP_PHASE, 2, 0);
    SetStatus(L"正在安装 Microsoft .NET Desktop Runtime " + version + L"…\n如弹出“用户账户控制”窗口，请点击“是”。", true);
    error.clear();
    int code = RunInstallerElevated(file, L"/install /quiet /norestart", 10 * 60 * 1000, error);
    DeleteDownloadFile(file);

    if (code == -2) {
        Finish(DONE_FAILED, L"未授予管理员权限，自动安装已取消。");
    }
    else if (code == -1 || code == -3) {
        Finish(DONE_FAILED, error.empty() ? L"无法完成安装。" : error);
    }
    else if (code == 1602) {
        Finish(DONE_FAILED, L"安装已被取消（错误代码 1602）。");
    }
    else if (code == 1618) {
        Finish(DONE_FAILED, L"另一个安装程序正在运行，请稍后再试（错误代码 1618）。");
    }
    else if (code == 0 || code == 3010 || code == 1638) {
        SetStatus(L"正在确认安装结果…", true);
        bool installed = false;
        for (int i = 0; i < 6; ++i) {
            if (DetectDotNet11()) { installed = true; break; }
            Sleep(800);
        }
        if (installed) Finish(DONE_OK);
        else Finish(DONE_RECHECK, L"安装程序已完成，但重新检测仍未发现 .NET 11 桌面运行时。");
    }
    else {
        wchar_t buf[64];
        swprintf_s(buf, L"%d", code);
        Finish(DONE_FAILED, std::wstring(L"安装程序返回错误代码 ") + buf + L"。");
    }
    CoUninitialize();
}

static void StartWorker() {
    g_dl.cancel.store(false);
    g_dl.downloaded.store(0);
    g_dl.total.store(0);
    g_lastBytes = 0;
    g_lastTick = 0;
    g_statusMarquee.store(true);
    {
        std::lock_guard<std::mutex> lock(g_statusMutex);
        g_statusText = L"正在获取 Microsoft .NET 11（x64）官方下载信息…";
    }
    g_phase.store(1);
    if (g_cancel) EnableWindow(g_cancel, TRUE);
    if (g_detail) SetWindowTextW(g_detail, L"");
    if (g_status && g_hwnd) PostMessageW(g_hwnd, WM_APP_STATUS, 0, 0);
    if (g_workerRunning.exchange(true)) return;
    std::thread(RunAttempt).detach();
}

static void UpdateProgress() {
    if (!g_detail) return;
    bool marquee = g_statusMarquee.load();
    LONG_PTR style = GetWindowLongPtrW(g_progress, GWL_STYLE);
    if (marquee) {
        if (!(style & PBS_MARQUEE)) {
            SetWindowLongPtrW(g_progress, GWL_STYLE, style | PBS_MARQUEE);
            SendMessageW(g_progress, PBM_SETMARQUEE, TRUE, 30);
        }
        SetWindowTextW(g_detail, L"");
        return;
    }
    if (style & PBS_MARQUEE) {
        SendMessageW(g_progress, PBM_SETMARQUEE, FALSE, 0);
        SetWindowLongPtrW(g_progress, GWL_STYLE, style & ~PBS_MARQUEE);
        SendMessageW(g_progress, PBM_SETPOS, 0, 0);
    }
    long long total = g_dl.total.load();
    long long downloaded = g_dl.downloaded.load();
    if (total <= 0) return;
    int position = (int)std::min<long long>(1000, std::max<long long>(0, downloaded * 1000 / total));
    SendMessageW(g_progress, PBM_SETPOS, position, 0);
    ULONGLONG now = GetTickCount64();
    if (g_lastTick == 0 || now - g_lastTick >= 300) {
        double seconds = (double)(now - g_lastTick) / 1000.0;
        double speed = g_lastTick == 0 ? 0.0 : (double)(downloaded - g_lastBytes) / seconds / (1024.0 * 1024.0);
        if (speed < 0) speed = 0;
        g_lastBytes = downloaded;
        g_lastTick = now;
        wchar_t buf[160];
        swprintf_s(buf, L"%.1f MB / %.1f MB    %.1f MB/s",
                   downloaded / 1048576.0, total / 1048576.0, speed);
        SetWindowTextW(g_detail, buf);
    }
}

static void ApplyStatus() {
    std::wstring text;
    {
        std::lock_guard<std::mutex> lock(g_statusMutex);
        text = g_statusText;
    }
    if (g_status) SetWindowTextW(g_status, text.c_str());
}

static HFONT MakeFont(int pointSize, int weight) {
    return CreateFontW(-MulDiv(pointSize, (int)g_dpi, 72), 0, 0, 0, weight, FALSE, FALSE, FALSE,
                       DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                       DEFAULT_PITCH | FF_DONTCARE, L"Microsoft YaHei UI");
}

static void EnsureFonts() {
    if (!g_font) g_font = MakeFont(9, FW_NORMAL);
    if (!g_fontTitle) g_fontTitle = MakeFont(12, FW_BOLD);
}

// 小屏幕 / 高 DPI 适配：窗口宽高不超过当前屏幕工作区（不含任务栏）的 90%，居中显示，
// 保证标题栏在工作区内可拖动、底部按钮不被挤出屏幕
static void FitWindowToWorkArea(int& w, int& h, int& x, int& y) {
    RECT work{};
    if (!SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0) || work.right <= work.left || work.bottom <= work.top) {
        work = RECT{ 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN) };
    }
    int workW = work.right - work.left;
    int workH = work.bottom - work.top;
    w = std::min<int>(w, workW * 9 / 10);
    h = std::min<int>(h, workH * 9 / 10);
    x = work.left + (workW - w) / 2;
    y = work.top + (workH - h) / 2;
}

static LRESULT CALLBACK ManualWndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    switch (msg) {
    case WM_COMMAND:
        switch (LOWORD(wParam)) {
        case ID_MANUAL_OPEN:
            ShellExecuteW(nullptr, L"open", kDotNetOfficialPage, nullptr, nullptr, SW_SHOWNORMAL);
            return 0;
        case ID_MANUAL_RELEASE:
            ShellExecuteW(nullptr, L"open", kReleasePage, nullptr, nullptr, SW_SHOWNORMAL);
            return 0;
        case ID_MANUAL_CLOSE:
            DestroyWindow(hwnd);
            return 0;
        }
        break;
    case WM_CLOSE:
        DestroyWindow(hwnd);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
}

static void ShowManualDialog(HWND parent, HINSTANCE hInst) {
    static bool registered = false;
    if (!registered) {
        WNDCLASSEXW wc{ sizeof(wc) };
        wc.lpfnWndProc = ManualWndProc;
        wc.hInstance = hInst;
        wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
        wc.lpszClassName = L"WhaleShellManualWindow";
        wc.hIcon = LoadIconW(hInst, MAKEINTRESOURCEW(1));
        RegisterClassExW(&wc);
        registered = true;
    }

    std::wstring url;
    {
        std::lock_guard<std::mutex> lock(g_urlMutex);
        url = g_lastInstallerUrl;
    }
    if (url.empty()) url = kDotNetOfficialPage;

    std::wstring text =
        L"可手动下载并安装 Microsoft .NET Desktop Runtime 11（x64）：\n\n"
        L"官网下载页：" + std::wstring(kDotNetOfficialPage) + L"\n"
        L"直接下载：" + url + L"\n\n"
        L"也可以下载自带运行时的 WhaleShell 版本：\n" + std::wstring(kReleasePage) + L"\n\n"
        L"安装完成后重新打开 WhaleShell 即可。";

    RECT rc{ 0, 0, S(860), S(330) };
    DWORD style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    AdjustWindowRectEx(&rc, style, FALSE, 0);
    int w = rc.right - rc.left, h = rc.bottom - rc.top;
    RECT pr{};
    if (parent && GetWindowRect(parent, &pr)) {
        // 以父窗口为中心
    }
    int x = parent ? (pr.left + pr.right - w) / 2 : (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
    int y = parent ? (pr.top + pr.bottom - h) / 2 : (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
    FitWindowToWorkArea(w, h, x, y);

    HWND dlg = CreateWindowExW(WS_EX_DLGMODALFRAME, L"WhaleShellManualWindow", L"手动下载运行环境", style,
                               x, y, w, h, parent, nullptr, hInst, nullptr);
    if (!dlg) return;

    // 控件按客户区排布：说明文字占满上方，按钮固定在底部
    RECT client{};
    GetClientRect(dlg, &client);
    int pad = S(24);
    int btnW = S(96), btnH = S(34);
    int btnY = client.bottom - S(56) - btnH;
    int labelH = std::max<int>(S(60), btnY - S(40));
    HWND label = CreateWindowExW(0, L"STATIC", text.c_str(), WS_CHILD | WS_VISIBLE | SS_LEFT,
                                 pad, S(20), client.right - pad * 2, labelH, dlg, nullptr, hInst, nullptr);
    SendMessageW(label, WM_SETFONT, (WPARAM)g_font, TRUE);
    HWND open = CreateWindowExW(0, L"BUTTON", L"打开官网下载页", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                pad, btnY, S(140), btnH, dlg, (HMENU)ID_MANUAL_OPEN, hInst, nullptr);
    HWND release = CreateWindowExW(0, L"BUTTON", L"打开发布页", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                   pad + S(140) + S(12), btnY, S(130), btnH, dlg, (HMENU)ID_MANUAL_RELEASE, hInst, nullptr);
    HWND close = CreateWindowExW(0, L"BUTTON", L"关闭", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                 client.right - pad - btnW, btnY, btnW, btnH, dlg, (HMENU)ID_MANUAL_CLOSE, hInst, nullptr);
    SendMessageW(open, WM_SETFONT, (WPARAM)g_font, TRUE);
    SendMessageW(release, WM_SETFONT, (WPARAM)g_font, TRUE);
    SendMessageW(close, WM_SETFONT, (WPARAM)g_font, TRUE);

    if (parent) EnableWindow(parent, FALSE);
    ShowWindow(dlg, SW_SHOW);
    UpdateWindow(dlg);

    MSG msg{};
    while (IsWindow(dlg) && GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(dlg, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if (parent) {
        EnableWindow(parent, TRUE);
        SetForegroundWindow(parent);
    }
}

// 首次启动的《免责声明与法律条款》：正文与托管端共用 terms.txt
static LRESULT CALLBACK TermsWndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    switch (msg) {
    case WM_COMMAND:
        switch (LOWORD(wParam)) {
        case IDOK:
            g_termsAccepted = true;
            DestroyWindow(hwnd);
            return 0;
        case IDCANCEL:
            g_termsAccepted = false;
            DestroyWindow(hwnd);
            return 0;
        }
        break;
    case WM_CLOSE:
        g_termsAccepted = false;
        DestroyWindow(hwnd);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
}

static bool ShowTermsDialog(HINSTANCE hInst) {
    static bool registered = false;
    if (!registered) {
        WNDCLASSEXW wc{ sizeof(wc) };
        wc.lpfnWndProc = TermsWndProc;
        wc.hInstance = hInst;
        wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
        wc.lpszClassName = L"WhaleShellTermsWindow";
        wc.hIcon = LoadIconW(hInst, MAKEINTRESOURCEW(1));
        RegisterClassExW(&wc);
        registered = true;
    }

    DWORD style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    RECT frame{ 0, 0, S(1000), S(780) };
    AdjustWindowRectEx(&frame, style, FALSE, 0);
    int borderW = (frame.right - frame.left) - S(1000);
    int borderH = (frame.bottom - frame.top) - S(780);
    int w = S(1000) + borderW, h = S(780) + borderH;
    int x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
    int y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
    FitWindowToWorkArea(w, h, x, y);

    // 控件按客户区排布：标题在上，正文占满中间（可滚动），按钮固定在右下角
    int clientW = w - borderW;
    int clientH = h - borderH;
    int pad = S(16);
    int btnW = S(110), btnH = S(34), btnGap = S(8);
    int btnY = clientH - pad - btnH;
    int allowX = clientW - pad - btnW * 2 - btnGap;
    int denyX = clientW - pad - btnW;
    int editY = S(48);
    int editH = btnY - S(16) - editY;
    if (editH < S(60)) editH = S(60);

    g_termsAccepted = false;
    HWND dlg = CreateWindowExW(WS_EX_DLGMODALFRAME, L"WhaleShellTermsWindow", L"免责声明与法律条款", style,
                               x, y, w, h, nullptr, nullptr, hInst, nullptr);
    if (!dlg) return false;

    HWND title = CreateWindowExW(0, L"STATIC", L"免责声明与法律条款", WS_CHILD | WS_VISIBLE | SS_LEFT,
                                 pad, S(12), clientW - pad * 2, S(28), dlg, nullptr, hInst, nullptr);
    SendMessageW(title, WM_SETFONT, (WPARAM)g_fontTitle, TRUE);

    HWND view = CreateWindowExW(WS_EX_CLIENTEDGE, L"EDIT", kTerms,
                                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL,
                                pad, editY, clientW - pad * 2, editH, dlg, (HMENU)ID_TERMS_VIEW, hInst, nullptr);
    SendMessageW(view, WM_SETFONT, (WPARAM)g_font, TRUE);

    HWND allow = CreateWindowExW(0, L"BUTTON", L"同意", WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
                                 allowX, btnY, btnW, btnH, dlg, (HMENU)IDOK, hInst, nullptr);
    HWND deny = CreateWindowExW(0, L"BUTTON", L"拒绝", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                denyX, btnY, btnW, btnH, dlg, (HMENU)IDCANCEL, hInst, nullptr);
    SendMessageW(allow, WM_SETFONT, (WPARAM)g_font, TRUE);
    SendMessageW(deny, WM_SETFONT, (WPARAM)g_font, TRUE);

    ShowWindow(dlg, SW_SHOW);
    UpdateWindow(dlg);
    SetFocus(allow);

    MSG msg{};
    while (IsWindow(dlg) && GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(dlg, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    return g_termsAccepted;
}

// 自绘模态提示框（替代 MessageBoxW）：实心背景、显示时立即完整绘制，
// 避免系统 MessageBox 在部分环境下只剩标题栏空白、要悬停才重绘
// buttons: 0 = 确定；1 = 确定/取消；2 = 是/否/取消
static int g_noticeResult = IDCANCEL;

static LRESULT CALLBACK NoticeWndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    switch (msg) {
    case WM_COMMAND:
        g_noticeResult = (int)LOWORD(wParam);
        DestroyWindow(hwnd);
        return 0;
    case WM_CLOSE:
        g_noticeResult = IDCANCEL;
        DestroyWindow(hwnd);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
}

static int ShowNoticeDialog(HINSTANCE hInst, const wchar_t* title, const std::wstring& text, int buttons) {
    static bool registered = false;
    if (!registered) {
        WNDCLASSEXW wc{ sizeof(wc) };
        wc.lpfnWndProc = NoticeWndProc;
        wc.hInstance = hInst;
        wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
        wc.lpszClassName = L"WhaleShellNoticeWindow";
        wc.hIcon = LoadIconW(hInst, MAKEINTRESOURCEW(1));
        RegisterClassExW(&wc);
        registered = true;
    }

    DWORD style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    RECT frame{ 0, 0, 10, 10 };
    AdjustWindowRectEx(&frame, style, FALSE, 0);
    int borderW = (frame.right - frame.left) - 10;
    int borderH = (frame.bottom - frame.top) - 10;

    RECT work{};
    if (!SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0) || work.right <= work.left || work.bottom <= work.top) {
        work = RECT{ 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN) };
    }
    int workW = work.right - work.left;
    int workH = work.bottom - work.top;
    int maxClientW = workW * 9 / 10 - borderW;
    int maxClientH = workH * 9 / 10 - borderH;

    int pad = S(24);
    int btnW = S(96), btnH = S(34), btnGap = S(8);
    int btnCount = buttons == 0 ? 1 : ((buttons == 1 || buttons == 3) ? 2 : 3);
    int btnRowW = btnCount * btnW + (btnCount - 1) * btnGap;

    int textW = std::min<int>(S(520), std::max<int>(S(240), maxClientW - pad * 2));
    int clientW = std::min<int>(std::max<int>(textW + pad * 2, btnRowW + pad * 2), maxClientW);
    textW = clientW - pad * 2;
    if (textW < S(120)) textW = S(120);

    HDC hdc = GetDC(nullptr);
    HGDIOBJ oldFont = SelectObject(hdc, g_font);
    RECT measured{ 0, 0, textW, 0 };
    DrawTextW(hdc, text.c_str(), (int)text.size(), &measured, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
    SelectObject(hdc, oldFont);
    ReleaseDC(nullptr, hdc);
    int textH = measured.bottom - measured.top;
    if (textH < S(20)) textH = S(20);

    int clientH = pad + textH + S(20) + btnH + pad;
    if (clientH > maxClientH) clientH = maxClientH;
    int realTextH = clientH - pad * 2 - btnH - S(20);
    if (realTextH < S(20)) realTextH = S(20);

    int w = clientW + borderW;
    int h = clientH + borderH;
    int x = work.left + (workW - w) / 2;
    int y = work.top + (workH - h) / 2;

    g_noticeResult = IDCANCEL;
    HWND dlg = CreateWindowExW(WS_EX_DLGMODALFRAME, L"WhaleShellNoticeWindow", title, style,
                               x, y, w, h, nullptr, nullptr, hInst, nullptr);
    if (!dlg) return IDCANCEL;

    HWND label = CreateWindowExW(0, L"STATIC", text.c_str(), WS_CHILD | WS_VISIBLE | SS_LEFT,
                                 pad, pad, textW, realTextH, dlg, nullptr, hInst, nullptr);
    SendMessageW(label, WM_SETFONT, (WPARAM)g_font, TRUE);

    static const wchar_t* kNames[3] = { L"确定", L"取消", L"是" };
    int ids[3];
    const wchar_t* texts[3];
    int n = 0;
    if (buttons == 0) {
        ids[n] = IDOK; texts[n] = kNames[0]; ++n;
    }
    else if (buttons == 1) {
        ids[n] = IDOK; texts[n] = kNames[0]; ++n;
        ids[n] = IDCANCEL; texts[n] = kNames[1]; ++n;
    }
    else if (buttons == 2) {
        ids[n] = IDYES; texts[n] = kNames[2]; ++n;
        ids[n] = IDNO; texts[n] = L"否"; ++n;
        ids[n] = IDCANCEL; texts[n] = kNames[1]; ++n;
    }
    else {
        ids[n] = IDYES; texts[n] = L"覆盖安装"; ++n;
        ids[n] = IDNO; texts[n] = L"直接启动"; ++n;
    }

    int btnY = clientH - pad - btnH;
    HWND defaultBtn = nullptr;
    for (int i = 0; i < n; ++i) {
        int bx = clientW - pad - (n - i) * btnW - (n - 1 - i) * btnGap;
        DWORD btnStyle = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (i == 0 ? BS_DEFPUSHBUTTON : 0);
        HWND b = CreateWindowExW(0, L"BUTTON", texts[i], btnStyle, bx, btnY, btnW, btnH, dlg,
                                 (HMENU)(INT_PTR)ids[i], hInst, nullptr);
        SendMessageW(b, WM_SETFONT, (WPARAM)g_font, TRUE);
        if (i == 0) defaultBtn = b;
    }

    // 立即完整绘制（实心背景 + 子控件），不依赖悬停重绘
    ShowWindow(dlg, SW_SHOW);
    UpdateWindow(dlg);
    RedrawWindow(dlg, nullptr, nullptr, RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
    SetForegroundWindow(dlg);
    if (defaultBtn) SetFocus(defaultBtn);

    MSG msg{};
    while (IsWindow(dlg) && GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(dlg, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    return g_noticeResult;
}

static void OnDone(HWND hwnd, HINSTANCE hInst, int kind) {
    g_workerRunning.store(false);
    g_phase.store(0);
    if (kind == DONE_OK) {
        g_installSucceeded = true;
        DestroyWindow(hwnd);
        return;
    }
    if (kind == DONE_CANCELLED) {
        DestroyWindow(hwnd);
        return;
    }
    std::wstring message;
    if (kind == DONE_RECHECK) {
        message = g_doneError + L"\n\n点击“是”重新下载并安装；点击“否”查看手动下载地址；点击“取消”退出程序。";
    }
    else {
        message = L"自动安装 .NET 运行时失败：\n" + g_doneError + L"\n\n点击“是”重试；点击“否”查看手动下载地址；点击“取消”退出程序。";
    }
    int choice = ShowNoticeDialog(hInst, L"WhaleShell", message, 2);
    if (choice == IDYES) {
        StartWorker();
        return;
    }
    if (choice == IDNO) ShowManualDialog(hwnd, hInst);
    DestroyWindow(hwnd);
}

static LRESULT CALLBACK MainWndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    switch (msg) {
    case WM_CREATE: {
        HINSTANCE hInst = ((CREATESTRUCTW*)lParam)->hInstance;
        EnsureFonts();
        RECT client{};
        GetClientRect(hwnd, &client);
        int pad = S(24);
        int innerW = client.right - pad * 2;
        int cancelY = client.bottom - S(26) - S(34);

        g_title = CreateWindowExW(0, L"STATIC", L"缺少运行环境：Microsoft .NET Desktop Runtime 11（x64）",
                                  WS_CHILD | WS_VISIBLE | SS_LEFT, pad, S(20), innerW, S(26),
                                  hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_title, WM_SETFONT, (WPARAM)g_fontTitle, TRUE);

        g_body = CreateWindowExW(0, L"STATIC",
                                 L"程序依靠该运行时启动。将自动下载微软官方安装包并静默安装，需要联网；安装时需要管理员权限。",
                                 WS_CHILD | WS_VISIBLE | SS_LEFT, pad, S(58), innerW, S(44),
                                 hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_body, WM_SETFONT, (WPARAM)g_font, TRUE);

        g_status = CreateWindowExW(0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | SS_LEFT,
                                   pad, S(112), innerW, S(42), hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_status, WM_SETFONT, (WPARAM)g_font, TRUE);

        g_progress = CreateWindowExW(0, PROGRESS_CLASSW, nullptr, WS_CHILD | WS_VISIBLE | PBS_SMOOTH,
                                     pad, S(160), innerW, S(20), hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_progress, PBM_SETRANGE32, 0, 1000);

        g_detail = CreateWindowExW(0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | SS_LEFT,
                                   pad, S(188), innerW, S(20), hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_detail, WM_SETFONT, (WPARAM)g_font, TRUE);

        g_cancel = CreateWindowExW(0, L"BUTTON", L"取消", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                   client.right - pad - S(96), cancelY, S(96), S(34), hwnd, (HMENU)ID_CANCEL, hInst, nullptr);
        SendMessageW(g_cancel, WM_SETFONT, (WPARAM)g_font, TRUE);
        return 0;
    }
    case WM_TIMER:
        if (wParam == ID_TIMER) UpdateProgress();
        return 0;
    case WM_APP_STATUS:
        ApplyStatus();
        return 0;
    case WM_APP_PHASE:
        if (wParam == 2) {
            if (g_cancel) EnableWindow(g_cancel, FALSE);
        }
        return 0;
    case WM_APP_DONE:
        OnDone(hwnd, (HINSTANCE)GetWindowLongPtrW(hwnd, GWLP_HINSTANCE), (int)wParam);
        return 0;
    case WM_COMMAND:
        if (LOWORD(wParam) == ID_CANCEL && HIWORD(wParam) == BN_CLICKED) {
            if (g_phase.load() == 2) return 0;
            g_dl.cancel.store(true);
            if (g_cancel) EnableWindow(g_cancel, FALSE);
            SetStatus(L"正在取消…", true);
            return 0;
        }
        break;
    case WM_CLOSE:
        if (g_phase.load() == 2) return 0;
        if (g_workerRunning.load()) {
            g_dl.cancel.store(true);
            if (g_cancel) EnableWindow(g_cancel, FALSE);
            SetStatus(L"正在取消…", true);
            return 0;
        }
        DestroyWindow(hwnd);
        return 0;
    case WM_DESTROY:
        KillTimer(hwnd, ID_TIMER);
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
}

static bool RunInstallerUi(HINSTANCE hInst) {
    WNDCLASSEXW wc{ sizeof(wc) };
    wc.lpfnWndProc = MainWndProc;
    wc.hInstance = hInst;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
    wc.lpszClassName = L"WhaleShellDependencyWindow";
    wc.hIcon = LoadIconW(hInst, MAKEINTRESOURCEW(1));
    wc.hIconSm = wc.hIcon;
    RegisterClassExW(&wc);

    g_dpi = GetDpiForSystem();
    RECT rc{ 0, 0, S(600), S(300) };
    DWORD style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    AdjustWindowRectEx(&rc, style, FALSE, 0);
    int w = rc.right - rc.left;
    int h = rc.bottom - rc.top;
    int x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
    int y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
    FitWindowToWorkArea(w, h, x, y);
    g_hwnd = CreateWindowExW(0, wc.lpszClassName, L"WhaleShell — 安装运行环境", style,
                             x, y, w, h, nullptr, nullptr, hInst, nullptr);
    if (!g_hwnd) return false;
    ShowWindow(g_hwnd, SW_SHOW);
    UpdateWindow(g_hwnd);
    SetTimer(g_hwnd, ID_TIMER, 120, nullptr);
    StartWorker();

    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(g_hwnd, &msg)) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    return g_installSucceeded;
}

static std::wstring GetModuleDir() {
    wchar_t buf[MAX_PATH * 4];
    DWORD n = GetModuleFileNameW(nullptr, buf, _countof(buf));
    std::wstring path(buf, n);
    size_t p = path.find_last_of(L"\\/");
    return p == std::wstring::npos ? L"." : path.substr(0, p);
}

static bool FileExistsW(const std::wstring& path) {
    DWORD attr = GetFileAttributesW(path.c_str());
    return attr != INVALID_FILE_ATTRIBUTES && !(attr & FILE_ATTRIBUTE_DIRECTORY);
}

// 与托管端判定一致：环境变量（本次已同意）、exe 同级 data、%LOCALAPPDATA%\WhaleShell\data
static bool ConsentAccepted() {
    wchar_t flag[8] = {};
    if (GetEnvironmentVariableW(L"WHALESHELL_CONSENT_GRANTED", flag, _countof(flag)) > 0 && wcscmp(flag, L"1") == 0)
        return true;
    if (FileExistsW(GetModuleDir() + L"\\data\\agreement_accepted")) return true;
    PWSTR localPtr = nullptr;
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &localPtr)) && localPtr) {
        std::wstring path = std::wstring(localPtr) + L"\\WhaleShell\\data\\agreement_accepted";
        CoTaskMemFree(localPtr);
        if (FileExistsW(path)) return true;
    }
    return false;
}

static bool EnsureDir(const std::wstring& path) {
    DWORD attr = GetFileAttributesW(path.c_str());
    if (attr != INVALID_FILE_ATTRIBUTES) return (attr & FILE_ATTRIBUTE_DIRECTORY) != 0;
    size_t p = path.find_last_of(L"\\/");
    if (p != std::wstring::npos && p > 2) {
        if (!EnsureDir(path.substr(0, p))) return false;
    }
    return CreateDirectoryW(path.c_str(), nullptr) || GetLastError() == ERROR_ALREADY_EXISTS;
}

static std::wstring LocalAppDataDir() {
    PWSTR ptr = nullptr;
    std::wstring dir;
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &ptr)) && ptr) {
        dir = ptr;
        CoTaskMemFree(ptr);
    }
    return dir;
}

// 与托管引导的 IsInstalled 判定一致：安装目录有 WhaleShell.exe；requireRuntime 时还要求自带 WebView2Runtime；
// app_version.txt 记录“版本|本体大小”且大小吻合
static bool InstalledVersionMatches(bool requireRuntime) {
    std::wstring dir = LocalAppDataDir();
    if (dir.empty()) return false;
    std::wstring root = dir + L"\\WhaleShell";
    std::wstring exe = root + L"\\WhaleShell.exe";
    if (!FileExistsW(exe)) return false;
    if (requireRuntime && !FileExistsW(root + L"\\WebView2Runtime\\msedgewebview2.exe")) return false;
    WIN32_FILE_ATTRIBUTE_DATA fad{};
    if (!GetFileAttributesExW(exe.c_str(), GetFileExInfoStandard, &fad)) return false;
    ULONGLONG exeSize = ((ULONGLONG)fad.nFileSizeHigh << 32) | fad.nFileSizeLow;

    HANDLE file = CreateFileW((root + L"\\app_version.txt").c_str(), GENERIC_READ,
                              FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
                              FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) return false;
    char buf[128] = {};
    DWORD got = 0;
    BOOL ok = ReadFile(file, buf, sizeof(buf) - 1, &got, nullptr);
    CloseHandle(file);
    if (!ok || got == 0) return false;
    std::wstring text(buf, buf + got);
    std::wstring expected = std::wstring(APP_VERSION_FULL) + L"|";
    if (text.compare(0, expected.size(), expected) != 0) return false;
    unsigned long long recorded = wcstoull(text.c_str() + expected.size(), nullptr, 10);
    return recorded == exeSize;
}

static bool WriteSmallFile(const std::wstring& path, const std::string& data) {
    HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) return false;
    DWORD written = 0;
    BOOL ok = WriteFile(file, data.data(), (DWORD)data.size(), &written, nullptr) && written == data.size();
    CloseHandle(file);
    return ok;
}

// 轻量版：把内嵌的本体安装到 %LOCALAPPDATA%\WhaleShell\WhaleShell.exe，并写 app_version.txt
static bool InstallEmbeddedApp(const std::wstring& installRoot, const std::wstring& exePath, std::wstring& error) {
    if (!EnsureDir(installRoot)) {
        error = FormatWinError(L"无法创建安装目录", GetLastError());
        return false;
    }

    HRSRC resource = FindResourceW(nullptr, MAKEINTRESOURCEW(RES_APP_ID), RT_RCDATA);
    if (!resource) {
        error = L"程序资源损坏：缺少内嵌主程序。";
        return false;
    }
    DWORD size = SizeofResource(nullptr, resource);
    HGLOBAL loaded = LoadResource(nullptr, resource);
    const BYTE* data = loaded ? (const BYTE*)LockResource(loaded) : nullptr;
    if (!data || size == 0) {
        error = L"程序资源损坏：无法读取内嵌主程序。";
        return false;
    }

    std::vector<BYTE> expectedHash;
    if (!ComputeSha256(data, size, expectedHash)) {
        error = L"无法计算内嵌主程序校验值。";
        return false;
    }

    bool upToDate = false;
    WIN32_FILE_ATTRIBUTE_DATA fad{};
    if (GetFileAttributesExW(exePath.c_str(), GetFileExInfoStandard, &fad) &&
        fad.nFileSizeHigh == 0 && fad.nFileSizeLow == size) {
        std::vector<BYTE> existingHash;
        if (HashFileSha256(exePath, existingHash) && existingHash == expectedHash) upToDate = true;
    }
    if (!upToDate) {
        std::wstring tempPath = exePath + L".tmp";
        HANDLE file = CreateFileW(tempPath.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
        if (file == INVALID_HANDLE_VALUE) {
            error = FormatWinError(L"无法写入程序文件", GetLastError());
            return false;
        }
        DWORD written = 0;
        BOOL ok = WriteFile(file, data, size, &written, nullptr) && written == size;
        if (ok) FlushFileBuffers(file);
        CloseHandle(file);
        if (!ok) {
            DWORD e = GetLastError();
            DeleteFileW(tempPath.c_str());
            error = FormatWinError(L"无法写入程序文件", e);
            return false;
        }
        if (!MoveFileExW(tempPath.c_str(), exePath.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
            DWORD e = GetLastError();
            DeleteFileW(tempPath.c_str());
            error = FormatWinError(L"无法替换程序文件", e);
            return false;
        }
    }

    wchar_t versionText[80];
    swprintf_s(versionText, L"%s|%lu", APP_VERSION_FULL, (unsigned long)size);
    std::string ascii;
    for (const wchar_t* p = versionText; *p; ++p) ascii.push_back((char)*p);
    WriteSmallFile(installRoot + L"\\app_version.txt", ascii);
    return true;
}

// 启动安装目录里的本体（工作目录 = 安装目录，data 落在安装目录\data）
static bool LaunchInstalledApp(const std::wstring& installRoot, std::wstring& error) {
    std::wstring exe = installRoot + L"\\WhaleShell.exe";
    std::wstring commandLine = L"\"" + exe + L"\"";
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};
    if (!CreateProcessW(exe.c_str(), commandLine.data(), nullptr, nullptr, FALSE, 0, nullptr,
                        installRoot.c_str(), &si, &pi)) {
        error = FormatWinError(L"无法启动 WhaleShell", GetLastError());
        return false;
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return true;
}

// 桌面快捷方式 WhaleShell.lnk -> 安装目录里的本体（已存在则覆盖）
static bool CreateDesktopShortcut(const std::wstring& targetExe) {
    PWSTR desk = nullptr;
    if (FAILED(SHGetKnownFolderPath(FOLDERID_Desktop, 0, nullptr, &desk)) || !desk) return false;
    std::wstring lnk = std::wstring(desk) + L"\\WhaleShell.lnk";
    CoTaskMemFree(desk);
    IShellLinkW* link = nullptr;
    if (FAILED(CoCreateInstance(CLSID_ShellLink, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&link)))) return false;
    link->SetPath(targetExe.c_str());
    std::wstring dir = targetExe.substr(0, targetExe.find_last_of(L"\\/"));
    link->SetWorkingDirectory(dir.c_str());
    link->SetIconLocation(targetExe.c_str(), 0);
    link->SetDescription(L"WhaleShell");
    IPersistFile* pf = nullptr;
    bool ok = false;
    if (SUCCEEDED(link->QueryInterface(IID_PPV_ARGS(&pf)))) {
        ok = SUCCEEDED(pf->Save(lnk.c_str(), TRUE));
        pf->Release();
    }
    link->Release();
    return ok;
}

// 安装完成后清掉安装包自身：用隐藏 cmd 等本进程退出后删除
static void ScheduleSelfDelete() {
    wchar_t selfBuf[MAX_PATH * 4];
    DWORD n = GetModuleFileNameW(nullptr, selfBuf, _countof(selfBuf));
    if (n == 0) return;
    wchar_t comspec[MAX_PATH] = L"cmd.exe";
    GetEnvironmentVariableW(L"ComSpec", comspec, MAX_PATH);
    std::wstring cmdLine = std::wstring(L"\"") + comspec +
        L"\" /c for /l %i in (1,1,60) do @(ping -n 2 127.0.0.1 >nul & del /f /q \"" + selfBuf +
        L"\" >nul 2>nul & if not exist \"" + selfBuf + L"\" exit)";
    STARTUPINFOW si{ sizeof(si) };
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_HIDE;
    PROCESS_INFORMATION pi{};
    if (CreateProcessW(nullptr, cmdLine.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW, nullptr, nullptr, &si, &pi)) {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
}

#ifdef OVERLAY_PAYLOAD

// 追加在自身 exe 尾部的 WhaleShellSetup.exe：提取到缓存目录，缓存大小吻合时直接复用
static bool ExtractOverlayPayload(std::wstring& outPath, std::wstring& error) {
    wchar_t selfBuf[MAX_PATH * 4];
    DWORD n = GetModuleFileNameW(nullptr, selfBuf, _countof(selfBuf));
    if (n == 0) {
        error = L"无法定位程序文件。";
        return false;
    }

    std::wstring cacheDir = LocalAppDataDir() + L"\\WhaleShell\\cache";
    if (!EnsureDir(cacheDir)) {
        error = FormatWinError(L"无法创建缓存目录", GetLastError());
        return false;
    }
    std::wstring target = cacheDir + L"\\WhaleShellSetup-" + APP_VERSION + L".exe";

    WIN32_FILE_ATTRIBUTE_DATA cached{};
    if (GetFileAttributesExW(target.c_str(), GetFileExInfoStandard, &cached)) {
        ULONGLONG cachedSize = ((ULONGLONG)cached.nFileSizeHigh << 32) | cached.nFileSizeLow;
        if (cachedSize == PAYLOAD_SIZE) {
            outPath = target;
            return true;
        }
    }

    HANDLE self = CreateFileW(selfBuf, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
                              FILE_FLAG_SEQUENTIAL_SCAN, nullptr);
    if (self == INVALID_HANDLE_VALUE) {
        error = FormatWinError(L"无法读取自身文件", GetLastError());
        return false;
    }
    LARGE_INTEGER fileSize{};
    if (!GetFileSizeEx(self, &fileSize) || fileSize.QuadPart < (LONGLONG)PAYLOAD_SIZE) {
        CloseHandle(self);
        error = L"程序文件不完整，请重新下载。";
        return false;
    }
    LARGE_INTEGER dataOffset{};
    dataOffset.QuadPart = fileSize.QuadPart - (LONGLONG)PAYLOAD_SIZE;
    if (!SetFilePointerEx(self, dataOffset, nullptr, FILE_BEGIN)) {
        DWORD e = GetLastError();
        CloseHandle(self);
        error = FormatWinError(L"无法读取安装数据", e);
        return false;
    }

    std::wstring temp = target + L".tmp";
    HANDLE out = CreateFileW(temp.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (out == INVALID_HANDLE_VALUE) {
        DWORD e = GetLastError();
        CloseHandle(self);
        error = FormatWinError(L"无法写入缓存文件", e);
        return false;
    }

    std::vector<char> buffer(1 << 20);
    ULONGLONG remaining = PAYLOAD_SIZE;
    bool ok = true;
    DWORD lastError = 0;
    while (remaining > 0 && ok) {
        DWORD want = (DWORD)std::min<ULONGLONG>(remaining, buffer.size());
        DWORD got = 0, written = 0;
        if (!ReadFile(self, buffer.data(), want, &got, nullptr) || got == 0) {
            ok = false;
            lastError = GetLastError();
            break;
        }
        if (!WriteFile(out, buffer.data(), got, &written, nullptr) || written != got) {
            ok = false;
            lastError = GetLastError();
            break;
        }
        remaining -= got;
    }
    if (ok) FlushFileBuffers(out);
    CloseHandle(out);
    CloseHandle(self);
    if (!ok) {
        DeleteFileW(temp.c_str());
        error = FormatWinError(L"释放安装程序失败", lastError);
        return false;
    }
    if (!MoveFileExW(temp.c_str(), target.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
        DWORD e = GetLastError();
        DeleteFileW(temp.c_str());
        error = FormatWinError(L"无法保存安装程序", e);
        return false;
    }
    outPath = target;
    return true;
}

// 启动托管自解压引导并等它退出；退出后删除缓存副本（重试时会重新提取）
static bool RunSetupPayload(const std::wstring& setupPath, std::wstring& error) {
    std::wstring commandLine = L"\"" + setupPath + L"\"";
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};
    if (!CreateProcessW(setupPath.c_str(), commandLine.data(), nullptr, nullptr, FALSE, 0, nullptr,
                        nullptr, &si, &pi)) {
        error = FormatWinError(L"无法启动安装程序", GetLastError());
        return false;
    }
    CloseHandle(pi.hThread);
    WaitForSingleObject(pi.hProcess, INFINITE);
    CloseHandle(pi.hProcess);
    DeleteFileW(setupPath.c_str());
    // 缓存目录已空则一并删除，不留空目录（安装成功后 WhaleShell 目录里有 data 等，不会删掉）
    std::wstring cacheDir = setupPath.substr(0, setupPath.find_last_of(L"\\/"));
    RemoveDirectoryW(cacheDir.c_str());
    std::wstring appDir = cacheDir.substr(0, cacheDir.find_last_of(L"\\/"));
    RemoveDirectoryW(appDir.c_str());
    return true;
}

#endif // OVERLAY_PAYLOAD

static bool EnsureDotNet(HINSTANCE hInst) {
    if (DetectDotNet11()) return true;
    // 条款同意后再确认一次：明确告知接下来要下载并安装 .NET
    if (ShowNoticeDialog(hInst, L"WhaleShell — 确认下载并安装运行环境", kInstallConfirm, 1) != IDOK) {
        return false;
    }
    return RunInstallerUi(hInst);
}

int APIENTRY wWinMain(HINSTANCE hInst, HINSTANCE, LPWSTR, int) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    INITCOMMONCONTROLSEX icc{ sizeof(icc), ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES };
    InitCommonControlsEx(&icc);
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    g_dpi = GetDpiForSystem();
    EnsureFonts();

    const std::wstring installRoot = LocalAppDataDir() + L"\\WhaleShell";
    const std::wstring appExe = installRoot + L"\\WhaleShell.exe";
#ifdef OVERLAY_PAYLOAD
    const bool requireRuntime = true;   // 自带 WebView2 版：安装目录里还要有自带的 WebView2Runtime
#else
    const bool requireRuntime = false;  // 轻量版：WebView2 用系统运行时，或本体运行时再自动安装
#endif

    // 已装好同版本：询问「覆盖安装」还是「直接启动」
    if (InstalledVersionMatches(requireRuntime)) {
        if (!EnsureDotNet(hInst)) {
            CoUninitialize();
            return 0;
        }
        int choice = ShowNoticeDialog(hInst, L"WhaleShell — 已安装",
            L"WhaleShell 已安装到：\n" + installRoot +
            L"\n\n点击“覆盖安装”重新安装（保留 data 数据）；点击“直接启动”打开已安装的程序。",
            3);
        if (choice != IDYES) {
            std::wstring launchError;
            if (!LaunchInstalledApp(installRoot, launchError)) {
                ShowNoticeDialog(hInst, L"WhaleShell", launchError, 0);
                CoUninitialize();
                return 1;
            }
            CoUninitialize();
            return 0;
        }
#ifdef OVERLAY_PAYLOAD
        // 覆盖安装：让托管引导直接继续安装，不再重复询问
        SetEnvironmentVariableW(L"WHALESHELL_OVERWRITE", L"1");
#endif
    }

    // 首次启动先弹条款；拒绝则直接退出，不下载、不安装、不释放、不建任何目录
    if (!ConsentAccepted()) {
        if (!ShowTermsDialog(hInst)) {
            CoUninitialize();
            return 0;
        }
        SetEnvironmentVariableW(L"WHALESHELL_CONSENT_GRANTED", L"1");
    }

    if (!EnsureDotNet(hInst)) {
        CoUninitialize();
        return 0;
    }

#ifdef OVERLAY_PAYLOAD
    // 提取追加在自身尾部的托管引导并等待其结束（安装完成或用户取消），随后清理缓存副本
    std::wstring setupPath, error;
    if (!ExtractOverlayPayload(setupPath, error) || !RunSetupPayload(setupPath, error)) {
        ShowNoticeDialog(hInst, L"WhaleShell", error, 0);
        CoUninitialize();
        return 1;
    }
    // 安装成功：托管引导已解压本体并建好桌面快捷方式，这里把安装包自身清掉（等本进程退出后删除）
    if (InstalledVersionMatches(true)) ScheduleSelfDelete();
    CoUninitialize();
    return 0;
#else
    // 轻量版：把内嵌本体安装到 %LOCALAPPDATA%\WhaleShell，建桌面快捷方式，启动本体，再清掉安装包自身
    std::wstring error;
    if (!InstallEmbeddedApp(installRoot, appExe, error)) {
        ShowNoticeDialog(hInst, L"WhaleShell", error, 0);
        CoUninitialize();
        return 1;
    }
    CreateDesktopShortcut(appExe);
    if (!LaunchInstalledApp(installRoot, error)) {
        ShowNoticeDialog(hInst, L"WhaleShell", error, 0);
        CoUninitialize();
        return 1;
    }
    ScheduleSelfDelete();
    CoUninitialize();
    return 0;
#endif
}
