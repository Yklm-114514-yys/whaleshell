#define WIN32_LEAN_AND_MEAN
#include "core.h"
#include "version.h"

#include <windows.h>
#include <commctrl.h>
#include <shlobj.h>
#include <shellapi.h>

#include <algorithm>
#include <atomic>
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

enum DoneKind { DONE_OK = 1, DONE_FAILED = 2, DONE_CANCELLED = 3, DONE_RECHECK = 4 };

static const wchar_t* kDotNetOfficialPage = L"https://dotnet.microsoft.com/zh-cn/download/dotnet/11.0";
static const wchar_t* kReleasePage = L"https://github.com/Yklm-114514-yys/whaleshell/releases/latest";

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

    HWND dlg = CreateWindowExW(WS_EX_DLGMODALFRAME, L"WhaleShellManualWindow", L"手动下载运行环境", style,
                               x, y, w, h, parent, nullptr, hInst, nullptr);
    if (!dlg) return;

    HWND label = CreateWindowExW(0, L"STATIC", text.c_str(), WS_CHILD | WS_VISIBLE | SS_LEFT,
                                 S(24), S(20), S(812), S(200), dlg, nullptr, hInst, nullptr);
    SendMessageW(label, WM_SETFONT, (WPARAM)g_font, TRUE);
    HWND open = CreateWindowExW(0, L"BUTTON", L"打开官网下载页", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                S(24), S(240), S(140), S(34), dlg, (HMENU)ID_MANUAL_OPEN, hInst, nullptr);
    HWND release = CreateWindowExW(0, L"BUTTON", L"打开发布页", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                   S(176), S(240), S(130), S(34), dlg, (HMENU)ID_MANUAL_RELEASE, hInst, nullptr);
    HWND close = CreateWindowExW(0, L"BUTTON", L"关闭", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                 S(740), S(240), S(96), S(34), dlg, (HMENU)ID_MANUAL_CLOSE, hInst, nullptr);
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
    int choice = MessageBoxW(hwnd, message.c_str(), L"WhaleShell", MB_YESNOCANCEL | MB_ICONERROR);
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
        g_font = MakeFont(9, FW_NORMAL);
        g_fontTitle = MakeFont(12, FW_BOLD);

        g_title = CreateWindowExW(0, L"STATIC", L"缺少运行环境：Microsoft .NET Desktop Runtime 11（x64）",
                                  WS_CHILD | WS_VISIBLE | SS_LEFT, S(24), S(20), S(552), S(26),
                                  hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_title, WM_SETFONT, (WPARAM)g_fontTitle, TRUE);

        g_body = CreateWindowExW(0, L"STATIC",
                                 L"程序依靠该运行时启动。将自动下载微软官方安装包并静默安装，需要联网；安装时需要管理员权限。",
                                 WS_CHILD | WS_VISIBLE | SS_LEFT, S(24), S(58), S(552), S(44),
                                 hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_body, WM_SETFONT, (WPARAM)g_font, TRUE);

        g_status = CreateWindowExW(0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | SS_LEFT,
                                   S(24), S(112), S(552), S(42), hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_status, WM_SETFONT, (WPARAM)g_font, TRUE);

        g_progress = CreateWindowExW(0, PROGRESS_CLASSW, nullptr, WS_CHILD | WS_VISIBLE | PBS_SMOOTH,
                                     S(24), S(160), S(552), S(20), hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_progress, PBM_SETRANGE32, 0, 1000);

        g_detail = CreateWindowExW(0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | SS_LEFT,
                                   S(24), S(188), S(552), S(20), hwnd, nullptr, hInst, nullptr);
        SendMessageW(g_detail, WM_SETFONT, (WPARAM)g_font, TRUE);

        g_cancel = CreateWindowExW(0, L"BUTTON", L"取消", WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                                   S(480), S(240), S(96), S(34), hwnd, (HMENU)ID_CANCEL, hInst, nullptr);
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

static bool EnsureDir(const std::wstring& path) {
    DWORD attr = GetFileAttributesW(path.c_str());
    if (attr != INVALID_FILE_ATTRIBUTES) return (attr & FILE_ATTRIBUTE_DIRECTORY) != 0;
    size_t p = path.find_last_of(L"\\/");
    if (p != std::wstring::npos && p > 2) {
        if (!EnsureDir(path.substr(0, p))) return false;
    }
    return CreateDirectoryW(path.c_str(), nullptr) || GetLastError() == ERROR_ALREADY_EXISTS;
}

// 只删除 appRoot 之下的旧版本子目录，绝不触碰任何 data 目录
static void DeleteTreeUnder(const std::wstring& appRoot, const std::wstring& path) {
    if (path.size() <= appRoot.size() + 1) return;
    if (_wcsnicmp(path.c_str(), appRoot.c_str(), appRoot.size()) != 0) return;
    if (path[appRoot.size()] != L'\\') return;
    DWORD attr = GetFileAttributesW(path.c_str());
    if (attr == INVALID_FILE_ATTRIBUTES) return;
    if (attr & FILE_ATTRIBUTE_DIRECTORY) {
        if (attr & FILE_ATTRIBUTE_REPARSE_POINT) {
            RemoveDirectoryW(path.c_str());
            return;
        }
        WIN32_FIND_DATAW fd{};
        HANDLE h = FindFirstFileW((path + L"\\*").c_str(), &fd);
        if (h != INVALID_HANDLE_VALUE) {
            do {
                if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
                DeleteTreeUnder(appRoot, path + L"\\" + fd.cFileName);
            } while (FindNextFileW(h, &fd));
            FindClose(h);
        }
        RemoveDirectoryW(path.c_str());
    }
    else {
        SetFileAttributesW(path.c_str(), FILE_ATTRIBUTE_NORMAL);
        DeleteFileW(path.c_str());
    }
}

static bool EnsureCachedApp(std::wstring& outExePath, std::wstring& error) {
    PWSTR localPtr = nullptr;
    if (FAILED(SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr, &localPtr)) || !localPtr) {
        error = L"无法定位本地应用数据目录。";
        return false;
    }
    std::wstring local(localPtr);
    CoTaskMemFree(localPtr);

    std::wstring appRoot = local + L"\\WhaleShell\\app";
    std::wstring versionDir = appRoot + L"\\" + APP_VERSION;
    std::wstring exePath = versionDir + L"\\WhaleShell.exe";
    if (!EnsureDir(appRoot) || !EnsureDir(versionDir)) {
        error = FormatWinError(L"无法创建程序缓存目录", GetLastError());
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

    // 清理 app 根目录下的旧版本目录；data 等其它目录一律不碰
    WIN32_FIND_DATAW fd{};
    HANDLE iterator = FindFirstFileW((appRoot + L"\\*").c_str(), &fd);
    if (iterator != INVALID_HANDLE_VALUE) {
        do {
            if (!(fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) continue;
            if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
            if (_wcsicmp(fd.cFileName, APP_VERSION) == 0) continue;
            if (_wcsicmp(fd.cFileName, L"data") == 0) continue;
            DeleteTreeUnder(appRoot, appRoot + L"\\" + fd.cFileName);
        } while (FindNextFileW(iterator, &fd));
        FindClose(iterator);
    }

    outExePath = exePath;
    return true;
}

static bool LaunchApp(const std::wstring& exePath, std::wstring& error) {
    std::wstring baseDir = GetModuleDir();
    SetEnvironmentVariableW(L"WHALESHELL_BASE_DIR", baseDir.c_str());
    std::wstring commandLine = L"\"" + exePath + L"\"";
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};
    if (!CreateProcessW(exePath.c_str(), commandLine.data(), nullptr, nullptr, FALSE, 0, nullptr,
                        baseDir.c_str(), &si, &pi)) {
        error = FormatWinError(L"无法启动 WhaleShell", GetLastError());
        return false;
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return true;
}

int APIENTRY wWinMain(HINSTANCE hInst, HINSTANCE, LPWSTR, int) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    INITCOMMONCONTROLSEX icc{ sizeof(icc), ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES };
    InitCommonControlsEx(&icc);
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

    if (!DetectDotNet11()) {
        if (!RunInstallerUi(hInst)) {
            CoUninitialize();
            return 0;
        }
    }

    std::wstring exePath, error;
    if (!EnsureCachedApp(exePath, error)) {
        MessageBoxW(nullptr, error.c_str(), L"WhaleShell", MB_OK | MB_ICONERROR);
        CoUninitialize();
        return 1;
    }
    if (!LaunchApp(exePath, error)) {
        MessageBoxW(nullptr, error.c_str(), L"WhaleShell", MB_OK | MB_ICONERROR);
        CoUninitialize();
        return 1;
    }
    CoUninitialize();
    return 0;
}
