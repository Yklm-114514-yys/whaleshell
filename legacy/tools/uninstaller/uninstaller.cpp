// WhaleShell 卸载器（C++ Win32，静态 CRT，不依赖 .NET）
// 由「已安装的应用/控制面板」或第三方卸载工具经注册表 UninstallString 调用，也可手动运行。
// 流程：复制自身到 %TEMP% 再执行 -> 关闭 WhaleShell / 私有 WebView2 进程 -> 询问是否删除 data
//       -> 清理程序目录、私有 WebView2Runtime、快捷方式、注册表卸载项 -> 自删除。
// 不需要管理员权限；删不掉的锁定文件先标记重启后删除，不行再写 HKCU RunOnce 下次登录清理。
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shlobj.h>
#include <shellapi.h>
#include <tlhelp32.h>

#include <algorithm>
#include <cwchar>
#include <string>
#include <vector>

#pragma comment(lib, "user32.lib")
#pragma comment(lib, "gdi32.lib")
#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "ole32.lib")

static UINT g_dpi = 96;
static HFONT g_font = nullptr;
static int g_dialogResult = 0;
static HINSTANCE g_hInst = nullptr;

static int S(int v) { return MulDiv(v, (int)g_dpi, 96); }

static HFONT MakeFont(int pointSize, int weight) {
    return CreateFontW(-MulDiv(pointSize, (int)g_dpi, 72), 0, 0, 0, weight, FALSE, FALSE, FALSE,
                       DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                       DEFAULT_PITCH | FF_DONTCARE, L"Microsoft YaHei UI");
}

static void EnsureFonts() {
    if (!g_font) g_font = MakeFont(9, FW_NORMAL);
}

struct BtnDef {
    int id;
    const wchar_t* text;
};

static LRESULT CALLBACK DialogWndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    switch (msg) {
    case WM_COMMAND:
        g_dialogResult = (int)LOWORD(wParam);
        DestroyWindow(hwnd);
        return 0;
    case WM_CLOSE:
        g_dialogResult = IDCANCEL;
        DestroyWindow(hwnd);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
}

// 自绘模态对话框：实心背景、显示时立即完整绘制；尺寸不超过当前屏幕工作区 90% 并居中
static int ShowDialog(const wchar_t* title, const std::wstring& text, const BtnDef* buttons, int count) {
    static bool registered = false;
    if (!registered) {
        WNDCLASSEXW wc{ sizeof(wc) };
        wc.lpfnWndProc = DialogWndProc;
        wc.hInstance = g_hInst;
        wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
        wc.lpszClassName = L"WhaleShellUninstallDialog";
        wc.hIcon = LoadIconW(g_hInst, MAKEINTRESOURCEW(1));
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
    int btnH = S(34), btnGap = S(8);
    int btnW = S(96);
    for (int i = 0; i < count; ++i) {
        int need = (int)wcslen(buttons[i].text) * S(18) + S(32);
        if (need > btnW) btnW = need;
    }
    int btnRowW = count * btnW + (count - 1) * btnGap;

    int textW = std::min<int>(S(540), std::max<int>(S(240), maxClientW - pad * 2));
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

    int w = clientW + borderW, h = clientH + borderH;
    int x = work.left + (workW - w) / 2;
    int y = work.top + (workH - h) / 2;

    g_dialogResult = IDCANCEL;
    HWND dlg = CreateWindowExW(WS_EX_DLGMODALFRAME, L"WhaleShellUninstallDialog", title, style, x, y, w, h,
                               nullptr, nullptr, g_hInst, nullptr);
    if (!dlg) return IDCANCEL;

    HWND label = CreateWindowExW(0, L"STATIC", text.c_str(), WS_CHILD | WS_VISIBLE | SS_LEFT,
                                 pad, pad, textW, realTextH, dlg, nullptr, g_hInst, nullptr);
    SendMessageW(label, WM_SETFONT, (WPARAM)g_font, TRUE);

    int btnY = clientH - pad - btnH;
    HWND defaultBtn = nullptr;
    for (int i = 0; i < count; ++i) {
        int bx = clientW - pad - (count - i) * btnW - (count - 1 - i) * btnGap;
        DWORD bs = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (i == 0 ? BS_DEFPUSHBUTTON : 0);
        HWND b = CreateWindowExW(0, L"BUTTON", buttons[i].text, bs, bx, btnY, btnW, btnH, dlg,
                                 (HMENU)(INT_PTR)buttons[i].id, g_hInst, nullptr);
        SendMessageW(b, WM_SETFONT, (WPARAM)g_font, TRUE);
        if (i == 0) defaultBtn = b;
    }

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
    return g_dialogResult;
}

// ===== 路径工具 =====

static std::wstring KnownFolder(REFKNOWNFOLDERID id) {
    PWSTR p = nullptr;
    std::wstring out;
    if (SUCCEEDED(SHGetKnownFolderPath(id, 0, nullptr, &p)) && p) {
        out = p;
        CoTaskMemFree(p);
    }
    return out;
}

static std::wstring TempPath() {
    wchar_t buf[MAX_PATH + 1] = {};
    DWORD n = GetTempPathW(MAX_PATH, buf);
    std::wstring s(buf, n);
    while (!s.empty() && (s.back() == L'\\' || s.back() == L'/')) s.pop_back();
    return s;
}

static std::wstring DirName(const std::wstring& path) {
    size_t p = path.find_last_of(L"\\/");
    return p == std::wstring::npos ? std::wstring() : path.substr(0, p);
}

static std::wstring GetSelfPath() {
    wchar_t buf[MAX_PATH * 4];
    DWORD n = GetModuleFileNameW(nullptr, buf, _countof(buf));
    return std::wstring(buf, n);
}

static bool Exists(const std::wstring& path) {
    return GetFileAttributesW(path.c_str()) != INVALID_FILE_ATTRIBUTES;
}

static bool IsDirectory(const std::wstring& path) {
    DWORD a = GetFileAttributesW(path.c_str());
    return a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0;
}

static bool PathUnder(const std::wstring& path, const std::wstring& dir) {
    if (path.size() <= dir.size()) return false;
    if (_wcsnicmp(path.c_str(), dir.c_str(), dir.size()) != 0) return false;
    wchar_t sep = path[dir.size()];
    return sep == L'\\' || sep == L'/';
}

// ===== 结束进程 =====

static void KillMatchingProcesses(const std::wstring& root, const std::wstring& exeArg) {
    for (int round = 0; round < 5; ++round) {
        int killed = 0;
        HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if (snap == INVALID_HANDLE_VALUE) break;
        PROCESSENTRY32W pe{ sizeof(pe) };
        if (Process32FirstW(snap, &pe)) {
            do {
                if (pe.th32ProcessID == GetCurrentProcessId()) continue;
                HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, FALSE, pe.th32ProcessID);
                if (!h) continue;
                wchar_t buf[MAX_PATH * 4] = {};
                DWORD len = _countof(buf);
                if (QueryFullProcessImageNameW(h, 0, buf, &len)) {
                    std::wstring path(buf, len);
                    bool match = PathUnder(path, root) ||
                                 (!exeArg.empty() && _wcsicmp(path.c_str(), exeArg.c_str()) == 0);
                    if (match && TerminateProcess(h, 0)) ++killed;
                }
                CloseHandle(h);
            } while (Process32NextW(snap, &pe));
        }
        CloseHandle(snap);
        if (killed == 0) break;
        Sleep(400);
    }
}

// ===== 文件删除 =====

static std::vector<std::wstring> g_locked;

static void DeleteTree(const std::wstring& path) {
    DWORD attr = GetFileAttributesW(path.c_str());
    if (attr == INVALID_FILE_ATTRIBUTES) return;
    if (attr & FILE_ATTRIBUTE_DIRECTORY) {
        WIN32_FIND_DATAW fd{};
        HANDLE h = FindFirstFileW((path + L"\\*").c_str(), &fd);
        if (h != INVALID_HANDLE_VALUE) {
            std::vector<std::wstring> kids;
            do {
                if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
                kids.push_back(path + L"\\" + fd.cFileName);
            } while (FindNextFileW(h, &fd));
            FindClose(h);
            for (auto& k : kids) DeleteTree(k);
        }
        SetFileAttributesW(path.c_str(), FILE_ATTRIBUTE_NORMAL);
        if (!RemoveDirectoryW(path.c_str())) g_locked.push_back(path);
    } else {
        SetFileAttributesW(path.c_str(), FILE_ATTRIBUTE_NORMAL);
        if (!DeleteFileW(path.c_str())) g_locked.push_back(path);
    }
}

// 删除 root 下除 keep 之外的所有内容；keep 为空时连 root 本身一起删
static void DeleteRootExcept(const std::wstring& root, const std::vector<std::wstring>& keep) {
    if (!IsDirectory(root)) return;
    WIN32_FIND_DATAW fd{};
    HANDLE h = FindFirstFileW((root + L"\\*").c_str(), &fd);
    if (h != INVALID_HANDLE_VALUE) {
        std::vector<std::wstring> kids;
        do {
            if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
            kids.push_back(root + L"\\" + fd.cFileName);
        } while (FindNextFileW(h, &fd));
        FindClose(h);
        for (auto& k : kids) {
            bool kept = false;
            for (auto& kp : keep) {
                if (_wcsicmp(k.c_str(), kp.c_str()) == 0) {
                    kept = true;
                    break;
                }
            }
            if (!kept) DeleteTree(k);
        }
    }
    bool keepInside = false;
    for (auto& kp : keep) {
        if (PathUnder(kp, root)) {
            keepInside = true;
            break;
        }
    }
    if (!keepInside) {
        SetFileAttributesW(root.c_str(), FILE_ATTRIBUTE_NORMAL);
        if (!RemoveDirectoryW(root.c_str())) g_locked.push_back(root);
    }
}

static void ScheduleRunOnce(const std::wstring& path) {
    HKEY key = nullptr;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce", 0, nullptr, 0,
                        KEY_SET_VALUE, nullptr, &key, nullptr) != ERROR_SUCCESS)
        return;
    wchar_t cmd[4000];
    if (IsDirectory(path)) {
        swprintf_s(cmd, L"cmd.exe /c rd /s /q \"%s\"", path.c_str());
    } else {
        swprintf_s(cmd, L"cmd.exe /c del /f /q \"%s\"", path.c_str());
    }
    RegSetValueExW(key, L"WhaleShellCleanup", 0, REG_SZ, (const BYTE*)cmd,
                   (DWORD)((wcslen(cmd) + 1) * sizeof(wchar_t)));
    RegCloseKey(key);
}

// 隐藏窗口的 cmd：等本进程退出后删除 %TEMP% 中的卸载器与临时目录（每秒重试一次，最多 90 次）
static void ScheduleSelfDelete(const std::wstring& selfExe, const std::wstring& tempDir) {
    wchar_t comspec[MAX_PATH] = L"cmd.exe";
    GetEnvironmentVariableW(L"ComSpec", comspec, MAX_PATH);
    std::wstring cmdLine = std::wstring(L"\"") + comspec +
        L"\" /c for /l %i in (1,1,90) do @(ping -n 2 127.0.0.1 >nul & del /f /q \"" + selfExe +
        L"\" >nul 2>nul & if not exist \"" + selfExe + L"\" (rd /s /q \"" + tempDir +
        L"\" >nul 2>nul & exit))";
    STARTUPINFOW si{ sizeof(si) };
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_HIDE;
    PROCESS_INFORMATION pi{};
    if (CreateProcessW(nullptr, cmdLine.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW, nullptr, nullptr, &si,
                       &pi)) {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
}

int APIENTRY wWinMain(HINSTANCE hInst, HINSTANCE, LPWSTR, int) {
    g_hInst = hInst;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    g_dpi = GetDpiForSystem();
    EnsureFonts();

    std::wstring mode, exeArg;
    bool child = false;
    int argc = 0;
    LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (argv) {
        for (int i = 1; i < argc; ++i) {
            std::wstring a = argv[i];
            if (a == L"--child") child = true;
            else if (a.rfind(L"--mode=", 0) == 0) mode = a.substr(7);
            else if (a.rfind(L"--exe=", 0) == 0) exeArg = a.substr(6);
        }
        LocalFree(argv);
    }

    std::wstring tempDir = TempPath() + L"\\WhaleShell-uninstall";
    std::wstring selfPath = GetSelfPath();

    // 第一段：把自身复制到 %TEMP% 再执行，保证卸载器本体可从程序目录删除
    if (!child) {
        CreateDirectoryW(tempDir.c_str(), nullptr);
        std::wstring dst = tempDir + L"\\uninstall.exe";
        if (!CopyFileW(selfPath.c_str(), dst.c_str(), FALSE)) {
            BtnDef ok[1] = { { IDOK, L"确定" } };
            ShowDialog(L"WhaleShell 卸载", L"无法启动卸载程序：复制到临时目录失败。", ok, 1);
            return 1;
        }
        std::wstring cmdLine = L"\"" + dst + L"\" --child";
        if (!mode.empty()) cmdLine += L" --mode=" + mode;
        if (!exeArg.empty()) cmdLine += L" --exe=\"" + exeArg + L"\"";
        STARTUPINFOW si{ sizeof(si) };
        PROCESS_INFORMATION pi{};
        if (!CreateProcessW(dst.c_str(), cmdLine.data(), nullptr, nullptr, FALSE, 0, nullptr, nullptr, &si, &pi)) {
            BtnDef ok[1] = { { IDOK, L"确定" } };
            ShowDialog(L"WhaleShell 卸载", L"无法启动卸载程序。", ok, 1);
            return 1;
        }
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        return 0;
    }

    if (mode.empty()) mode = L"install";
    std::wstring local = KnownFolder(FOLDERID_LocalAppData);
    std::wstring root = local + L"\\WhaleShell";

    // 卸载确认
    {
        BtnDef ask[2] = { { IDOK, L"确定卸载" }, { IDCANCEL, L"取消" } };
        std::wstring msg = L"确定要卸载 WhaleShell 吗？\n\n将关闭正在运行的 WhaleShell 与它使用的 WebView2 进程，"
                           L"并删除已安装的程序文件。";
        if (ShowDialog(L"WhaleShell 卸载", msg, ask, 2) != IDOK) return 0;
    }

    // 1. 先关闭 WhaleShell 与私有 WebView2 进程
    KillMatchingProcesses(root, exeArg);
    Sleep(300);

    // 2. 询问是否删除本地数据
    std::vector<std::wstring> dataDirs;
    dataDirs.push_back(root + L"\\data");
    if (!exeArg.empty()) {
        std::wstring d2 = DirName(exeArg) + L"\\data";
        if (_wcsicmp(d2.c_str(), dataDirs[0].c_str()) != 0) dataDirs.push_back(d2);
    }
    std::vector<std::wstring> existingData;
    for (auto& d : dataDirs) {
        if (IsDirectory(d)) existingData.push_back(d);
    }
    bool deleteData = false;
    if (!existingData.empty()) {
        std::wstring list;
        for (auto& d : existingData) list += L"  " + d + L"\n";
        BtnDef btns[2] = { { IDNO, L"保留数据" }, { IDYES, L"删除数据" } };
        std::wstring msg = L"是否同时删除本地数据？\n\n本地数据包括登录状态、Cookie 与网页缓存（data 文件夹）：\n" + list +
                           L"\n点击“删除数据”将一并删除；点击“保留数据”则保留，下次安装可以继续使用。";
        deleteData = ShowDialog(L"WhaleShell 卸载", msg, btns, 2) == IDYES;
    }

    // 3. 删除程序目录、私有 WebView2Runtime、data（若选择删除）、程序 exe、快捷方式、注册表
    std::vector<std::wstring> keep;
    if (!deleteData) keep = existingData;

    for (auto& d : existingData) {
        if (!PathUnder(d, root) && deleteData) DeleteTree(d);
    }
    DeleteRootExcept(root, keep);

    if (!exeArg.empty() && Exists(exeArg)) {
        SetFileAttributesW(exeArg.c_str(), FILE_ATTRIBUTE_NORMAL);
        if (!DeleteFileW(exeArg.c_str())) g_locked.push_back(exeArg);
    }

    std::wstring appData = KnownFolder(FOLDERID_RoamingAppData);
    std::wstring startMenu = appData + L"\\Microsoft\\Windows\\Start Menu\\Programs";
    std::vector<std::wstring> shortcuts = {
        startMenu + L"\\WhaleShell.lnk",
        startMenu + L"\\WhaleShell\\WhaleShell.lnk",
        KnownFolder(FOLDERID_Desktop) + L"\\WhaleShell.lnk",
        KnownFolder(FOLDERID_PublicDesktop) + L"\\WhaleShell.lnk",
    };
    for (auto& s : shortcuts) {
        if (Exists(s)) DeleteFileW(s.c_str());
    }
    RemoveDirectoryW((startMenu + L"\\WhaleShell").c_str());

    RegDeleteTreeW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\WhaleShell");

    // 4. 删不掉的锁定文件：先标记重启后删除，无权限时改写 RunOnce 下次登录清理
    bool needReboot = false;
    bool needRunOnce = false;
    for (auto& p : g_locked) {
        if (MoveFileExW(p.c_str(), nullptr, MOVEFILE_DELAY_UNTIL_REBOOT)) {
            needReboot = true;
        } else {
            ScheduleRunOnce(p);
            needRunOnce = true;
        }
    }

    // 5. 完成提示
    {
        std::wstring done = L"WhaleShell 已卸载。";
        if (needReboot) done += L"\n\n部分文件目前仍被占用，已标记为在下次重启后自动删除。";
        else if (needRunOnce) done += L"\n\n部分文件目前仍被占用，已安排在下次登录后自动清理。";
        BtnDef ok[1] = { { IDOK, L"确定" } };
        ShowDialog(L"WhaleShell 卸载", done, ok, 1);
    }

    // 6. 删除 %TEMP% 中的自己与临时目录（下次启动前由隐藏 cmd 清理）
    ScheduleSelfDelete(selfPath, tempDir);
    CoUninitialize();
    return 0;
}
