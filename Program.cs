using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace WhaleShell;

internal static class Program
{
    private const string AppName = "WhaleShell";
    private const string SingleInstanceName = @"Local\WhaleShell.SingleInstance";
    private static Mutex? singleInstance;
    private static bool unhandledErrorShowing;

    [DllImport("user32.dll")]
    private static extern bool ShowWindowAsync(IntPtr hWnd, int nCmdShow);

    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(IntPtr hWnd);

    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern int GetWindowTextLength(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern IntPtr GetWindow(IntPtr hWnd, uint cmd);

    [DllImport("user32.dll")]
    private static extern bool IsIconic(IntPtr hWnd);

    [STAThread]
    private static void Main()
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
        Application.ThreadException += (_, e) => HandleUnhandledException(e.Exception);
        AppDomain.CurrentDomain.UnhandledException += (_, e) => HandleUnhandledException(e.ExceptionObject as Exception);
        TaskScheduler.UnobservedTaskException += (_, e) =>
        {
            HandleUnhandledException(e.Exception);
            e.SetObserved();
        };
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        // 内置 NET 版的单文件本体如果在安装目录之外运行，就当作安装包：装到 %LOCALAPPDATA%\WhaleShell 再启动
        string installRoot = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "WhaleShell");
        string selfPath = Environment.ProcessPath ?? "";
        if (!IsInInstallDir(selfPath, installRoot))
        {
            InstallFromPackage(installRoot, selfPath);
            return;
        }

        singleInstance = new Mutex(true, SingleInstanceName, out bool createdNew);
        if (!createdNew)
        {
            try { singleInstance.Dispose(); } catch (Exception) { }
            singleInstance = null;
            ActivateExistingInstance();
            return;
        }

        try
        {
            DiagnosticLog.Write($"启动：版本 {AppInfo.ShortVersion}，exe：{selfPath}");

            var browserFolder = BundledRuntimeFolder();
            bool missingWebView2 = !DependencySetup.WebView2Available(browserFolder);

            // 首次启动：先弹免责声明与法律条款；拒绝则直接退出，不下载、不安装、不建 data
            if (!AppPaths.ConsentAccepted())
            {
                using var consent = new ConsentForm(AppIcon.Load());
                if (consent.ShowDialog() != DialogResult.Yes) return;
            }

            // 缺少 WebView2：先弹确认说明要下载安装什么，用户再点一次确认才开工；取消则退出，同样不建 data
            if (missingWebView2 && !DependencySetup.EnsureWebView2(browserFolder)) return;

            // 条款已同意、依赖就绪，此时才创建 data 并记录同意时间
            AppPaths.EnsureConsentMarker();

            // 登记「已安装的应用」卸载项并释放卸载器（四版本统一）
            InstallRegistration.Ensure();

            Application.Run(new MainForm());
        }
        finally
        {
            ReleaseSingleInstance();
        }
    }

    private static void HandleUnhandledException(Exception? ex)
    {
        try
        {
            ex ??= new Exception("未知异常。");
            DiagnosticLog.Write("未处理异常：\r\n" + ex);
            if (unhandledErrorShowing) return;
            unhandledErrorShowing = true;
            try
            {
                NoticeDialog.Ask("WhaleShell", "程序发生错误：\n" + ex.Message + "\n\n详细信息已记录：\n" + DiagnosticLog.FilePath,
                    MessageBoxButtons.OK);
            }
            finally
            {
                unhandledErrorShowing = false;
            }
        }
        catch (Exception)
        {
        }
    }

    private static void ActivateExistingInstance()
    {
        string? currentPath = null;
        try { currentPath = Path.GetFullPath(Environment.ProcessPath ?? ""); } catch (Exception) { }

        for (int attempt = 0; attempt < 10; attempt++)
        {
            foreach (var process in Process.GetProcessesByName("WhaleShell"))
            {
                try
                {
                    if (process.Id == Environment.ProcessId) continue;
                    string? processPath = null;
                    try { processPath = process.MainModule?.FileName; } catch (Exception) { }
                    if (currentPath == null || processPath == null ||
                        !string.Equals(Path.GetFullPath(processPath), currentPath, StringComparison.OrdinalIgnoreCase)) continue;

                    IntPtr hwnd = FindMainWindow(process.Id);
                    if (hwnd == IntPtr.Zero) continue;

                    ShowWindowAsync(hwnd, 9); // SW_RESTORE
                    SetForegroundWindow(hwnd);
                    return;
                }
                finally
                {
                    process.Dispose();
                }
            }
            if (attempt < 9) Thread.Sleep(300);
        }
    }

    // Process.MainWindowHandle 可能命中同进程里的无标题浮层窗口，这里按「可见、无宿主、有标题」挑真正的主窗口
    private static IntPtr FindMainWindow(int processId)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hWnd, _) =>
        {
            GetWindowThreadProcessId(hWnd, out uint pid);
            if (pid != (uint)processId) return true;
            if (!IsWindowVisible(hWnd) || GetWindow(hWnd, 4) != IntPtr.Zero || GetWindowTextLength(hWnd) == 0) return true;
            found = hWnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    internal static void ReleaseSingleInstance()
    {
        var mutex = singleInstance;
        singleInstance = null;
        if (mutex == null) return;
        try { mutex.ReleaseMutex(); } catch (Exception) { }
        try { mutex.Dispose(); } catch (Exception) { }
    }

    private static bool IsInInstallDir(string exePath, string installRoot)
    {
        try
        {
            return string.Equals(Path.GetFullPath(exePath), Path.Combine(installRoot, "WhaleShell.exe"),
                StringComparison.OrdinalIgnoreCase);
        }
        catch (Exception)
        {
            return false;
        }
    }

    // 单文件本体从别处运行（例如桌面上的 WhaleShell-<版本>-selfcontained.exe）：
    // 弹条款 -> 复制本体到安装目录 -> 写 app_version -> 建桌面快捷方式 -> 启动安装后的本体 -> 清掉安装包自身
    private static void InstallFromPackage(string installRoot, string selfPath)
    {
        if (string.IsNullOrEmpty(selfPath)) return;
        string appExe = Path.Combine(installRoot, "WhaleShell.exe");

        if (!AppPaths.ConsentAccepted())
        {
            using var consent = new ConsentForm(AppIcon.Load());
            if (consent.ShowDialog() != DialogResult.Yes) return;
        }

        if (File.Exists(appExe))
        {
            var choice = NoticeDialog.AskCustom("WhaleShell — 已安装",
                "WhaleShell 已安装到：\n" + installRoot +
                "\n\n点击“覆盖安装”重新安装（保留 data 数据）；点击“直接启动”打开已安装的程序。",
                ("覆盖安装", DialogResult.Yes), ("直接启动", DialogResult.No));
            if (choice != DialogResult.Yes)
            {
                LaunchInstalled(appExe, installRoot);
                return;
            }
        }

        try
        {
            Directory.CreateDirectory(installRoot);
            string temp = appExe + ".tmp";
            File.Copy(selfPath, temp, true);
            File.Move(temp, appExe, true);
        }
        catch (Exception ex)
        {
            NoticeDialog.Ask("WhaleShell", "安装失败：\n" + ex.Message, MessageBoxButtons.OK);
            return;
        }

        var version = AppInfo.Version;
        try
        {
            File.WriteAllText(Path.Combine(installRoot, "app_version.txt"),
                version + "|" + new FileInfo(appExe).Length);
            string dataDir = Path.Combine(installRoot, "data");
            Directory.CreateDirectory(dataDir);
            AppPaths.WriteConsentMarkerIfNeeded(dataDir);
        }
        catch (Exception)
        {
        }

        ShellHelper.CreateDesktopShortcut(appExe);
        LaunchInstalled(appExe, installRoot);
        ShellHelper.DeleteFileLater(selfPath);
    }

    private static void LaunchInstalled(string appExe, string installDir)
    {
        try
        {
            Process.Start(new ProcessStartInfo(appExe) { UseShellExecute = false, WorkingDirectory = installDir });
        }
        catch (Exception)
        {
        }
    }

    // 自带运行时目录：只有目录里的 WebView2 确实可用时才采用，否则交给系统运行时；
    // 避免「目录存在但不可用」时误判为缺失并反复走下载安装
    public static string? BundledRuntimeFolder()
    {
        var dir = Path.Combine(AppPaths.BaseDir, "WebView2Runtime");
        if (!File.Exists(Path.Combine(dir, "msedgewebview2.exe"))) return null;
        try
        {
            CoreWebView2Environment.GetAvailableBrowserVersionString(dir);
            return dir;
        }
        catch (Exception)
        {
            return null;
        }
    }
}

internal static class AppPaths
{
    // 由原生引导设定的基础目录优先：托管 exe 释放到 LocalAppData 时，data 仍落在原生 exe 同级
    public static string BaseDir { get; } = ResolveBaseDir();

    private static string ExeData => Path.Combine(BaseDir, "data");

    private static string FallbackData => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "WhaleShell", "data");

    private static string ResolveBaseDir()
    {
        var overridden = Environment.GetEnvironmentVariable("WHALESHELL_BASE_DIR");
        if (!string.IsNullOrWhiteSpace(overridden))
        {
            try { return Path.GetFullPath(overridden); }
            catch (Exception) { }
        }
        return AppContext.BaseDirectory;
    }

    internal static string CurrentTermsHash()
    {
        try
        {
            var asm = typeof(Program).Assembly;
            var name = asm.GetManifestResourceNames().FirstOrDefault(n => n.EndsWith("terms.txt", StringComparison.OrdinalIgnoreCase));
            if (name == null) return "";
            using var stream = asm.GetManifestResourceStream(name);
            if (stream == null) return "";
            using var ms = new MemoryStream();
            stream.CopyTo(ms);
            return ConsentMarker.ComputeTermsHash(ms.ToArray());
        }
        catch (Exception)
        {
            return "";
        }
    }

    private static ConsentMarkerState MarkerState() => MarkerState(ExeData, FallbackData);

    private static ConsentMarkerState MarkerState(string firstDir, string secondDir)
    {
        string hash = CurrentTermsHash();
        foreach (var dir in new[] { firstDir, secondDir })
        {
            try
            {
                string path = Path.Combine(dir, ConsentMarker.FileName);
                if (File.Exists(path)) return ConsentMarker.Evaluate(File.ReadAllText(path), hash);
            }
            catch (Exception)
            {
            }
        }
        return ConsentMarkerState.Missing;
    }

    // 原生引导缺 .NET 时已弹过条款并得到同意，用环境变量告知，避免同一次启动重复弹窗
    public static bool ConsentAccepted() =>
        Environment.GetEnvironmentVariable("WHALESHELL_CONSENT_GRANTED") == "1" ||
        MarkerState() is ConsentMarkerState.Accepted or ConsentMarkerState.LegacyAccepted;

    public static string ResolveDataDir()
    {
        try
        {
            Directory.CreateDirectory(ExeData);
            return ExeData;
        }
        catch (Exception)
        {
            Directory.CreateDirectory(FallbackData);
            return FallbackData;
        }
    }

    internal static void EnsureConsentMarker()
    {
        try
        {
            var state = MarkerState();
            if (state == ConsentMarkerState.Accepted) return;

            DateTime acceptedAt = state == ConsentMarkerState.LegacyAccepted
                ? ConsentMarker.ExtractAcceptedAt(ReadFirstMarker(), DateTime.Now)
                : DateTime.Now;
            string dataDir = ResolveDataDir();
            File.WriteAllText(Path.Combine(dataDir, ConsentMarker.FileName),
                ConsentMarker.Format(acceptedAt, CurrentTermsHash()), new UTF8Encoding(false));
        }
        catch (Exception)
        {
        }
    }

    internal static void WriteConsentMarkerIfNeeded(string dataDir)
    {
        try
        {
            string hash = CurrentTermsHash();
            string path = Path.Combine(dataDir, ConsentMarker.FileName);
            ConsentMarkerState state = File.Exists(path)
                ? ConsentMarker.Evaluate(File.ReadAllText(path), hash)
                : ConsentMarkerState.Missing;
            if (state == ConsentMarkerState.Accepted) return;

            DateTime acceptedAt = state == ConsentMarkerState.LegacyAccepted
                ? ConsentMarker.ExtractAcceptedAt(File.ReadAllText(path), DateTime.Now)
                : DateTime.Now;
            Directory.CreateDirectory(dataDir);
            File.WriteAllText(path, ConsentMarker.Format(acceptedAt, hash), new UTF8Encoding(false));
        }
        catch (Exception)
        {
        }
    }

    private static string? ReadFirstMarker()
    {
        foreach (var dir in new[] { ExeData, FallbackData })
        {
            try
            {
                string path = Path.Combine(dir, ConsentMarker.FileName);
                if (File.Exists(path)) return File.ReadAllText(path);
            }
            catch (Exception)
            {
            }
        }
        return null;
    }
}

internal static class AppIcon
{
    private static Icon? cached;

    public static Icon Load()
    {
        if (cached != null) return cached;
        var asm = Assembly.GetExecutingAssembly();
        var name = asm.GetManifestResourceNames().FirstOrDefault(n => n.EndsWith("icon.ico", StringComparison.OrdinalIgnoreCase));
        if (name != null)
        {
            using var stream = asm.GetManifestResourceStream(name);
            if (stream != null) return cached = new Icon(stream);
        }
        return cached = Icon.ExtractAssociatedIcon(Application.ExecutablePath)!;
    }
}

// 登录认证弹窗：与主窗口共用同一个 CoreWebView2 环境，Cookie、localStorage 自然共享
internal sealed class AuthWindow : Form
{
    private readonly WebView2 webView = new() { Dock = DockStyle.Fill };

    public AuthWindow()
    {
        Text = "登录";
        Icon = AppIcon.Load();
        ShowInTaskbar = false;
        StartPosition = FormStartPosition.CenterParent;
        MinimizeBox = false;
        Width = 560;
        Height = 780;
        Font = new Font("Microsoft YaHei UI", 9F);
        Controls.Add(webView);
    }

    protected override void OnLoad(EventArgs e)
    {
        base.OnLoad(e);
        var work = Screen.FromControl(this).WorkingArea;
        Width = Math.Min(Width, Math.Max(360, (int)(work.Width * 0.9)));
        Height = Math.Min(Height, Math.Max(480, (int)(work.Height * 0.9)));
        if (Owner != null)
        {
            Location = new Point(
                Owner.Left + (Owner.Width - Width) / 2,
                Owner.Top + (Owner.Height - Height) / 2);
        }
    }

    public async Task<CoreWebView2> InitAsync(CoreWebView2Environment environment)
    {
        await webView.EnsureCoreWebView2Async(environment);
        var core = webView.CoreWebView2 ?? throw new InvalidOperationException("WebView2 初始化失败。");
        core.Settings.AreDefaultContextMenusEnabled = false;
        core.Settings.AreDevToolsEnabled = false;
        core.Settings.IsStatusBarEnabled = false;

        // 认证页调用 window.close() 时（登录完成或用户取消），关掉弹窗
        core.WindowCloseRequested += (_, _) => Close();

        // 登录回跳站内时自动关闭，避免留下已登录的认证页
        core.NavigationCompleted += (_, e) =>
        {
            if (e.IsSuccess && Uri.TryCreate(core.Source, UriKind.Absolute, out var uri) &&
                NavigationPolicy.IsInternalHost(uri))
                BeginInvoke(new Action(Close));
        };

        // 弹窗里再开弹窗的流程，一律在当前弹窗内跳转
        core.NewWindowRequested += (_, e) =>
        {
            e.Handled = true;
            if (Uri.TryCreate(e.Uri, UriKind.Absolute, out var target) && target.Scheme is "http" or "https")
                core.Navigate(e.Uri);
        };

        return core;
    }
}

internal sealed class MainForm : Form
{
    private const string HomeUrl = "https://chat.deepseek.com";
    private const string AppTitle = "WhaleShell";
    private const int WM_SETICON = 0x0080;
    private const int ICON_SMALL = 0;
    private const int ICON_BIG = 1;
    private const int DWMWA_CAPTION_COLOR = 35;
    private const int DWMWA_TEXT_COLOR = 36;
    internal const int TitleBarColor = 0x00FFFFFF;
    internal const int TitleBarTextColor = 0x000000;

    private enum ErrorAction { Reload, Restart, RetryInit }

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessage(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam);

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hWnd, int attribute, ref int value, int size);

    private readonly WebView2 webView = new() { Dock = DockStyle.Fill };
    private readonly Icon appIcon = AppIcon.Load();
    private readonly Panel errorPanel;
    private readonly Label errorLabel;
    private readonly Button retry;
    private ErrorAction errorAction = ErrorAction.Reload;
    private bool webViewReady;
    private bool initPending;
    private CoreWebView2Environment? environment;
    private bool applyingIcon;
    private ulong suppressedNavigationId;

    public MainForm()
    {
        Icon = appIcon;
        Text = AppTitle;
        Width = 1280;
        Height = 860;
        WindowState = FormWindowState.Maximized;
        StartPosition = FormStartPosition.CenterScreen;

        errorPanel = new Panel { Dock = DockStyle.Fill, BackColor = Color.White, Visible = false };
        errorLabel = new Label
        {
            Text = "网络异常，页面加载失败。\n请检查网络连接后点击“重试”。",
            Dock = DockStyle.Fill,
            TextAlign = ContentAlignment.MiddleCenter,
            Font = new Font("Microsoft YaHei UI", 11F)
        };
        retry = new Button { Text = "重试", Size = new Size(120, 36) };
        retry.Click += async (_, _) => await OnRetryAsync();
        var errorTable = new TableLayoutPanel { Dock = DockStyle.Fill, RowCount = 2, ColumnCount = 1 };
        errorTable.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
        errorTable.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        errorTable.Controls.Add(errorLabel, 0, 0);
        errorTable.Controls.Add(retry, 0, 1);
        errorPanel.Controls.Add(errorTable);

        Controls.Add(webView);
        Controls.Add(errorPanel);
        Load += async (_, _) => await InitAsync();
    }

    // WebView2 会把网页 favicon 通过 WM_SETICON 设成窗口图标，这里一律拦掉，任务栏只认自己的图标
    protected override void WndProc(ref Message m)
    {
        if (m.Msg == WM_SETICON && !applyingIcon) return;
        base.WndProc(ref m);
    }

    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        ApplyIcon();
        ApplyTitleBarColor(Handle);
    }

    private void ApplyIcon()
    {
        applyingIcon = true;
        try
        {
            SendMessage(Handle, WM_SETICON, ICON_BIG, appIcon.Handle);
            SendMessage(Handle, WM_SETICON, ICON_SMALL, appIcon.Handle);
        }
        finally
        {
            applyingIcon = false;
        }
    }

    // 标题栏固定纯白、标题文字纯黑，不随系统强调色、深浅色主题和窗口激活状态变化；Win10 及更早系统不支持这两个属性，调用无效即可
    internal static void ApplyTitleBarColor(IntPtr handle)
    {
        int color = TitleBarColor;
        int textColor = TitleBarTextColor;
        DwmSetWindowAttribute(handle, DWMWA_CAPTION_COLOR, ref color, sizeof(int));
        DwmSetWindowAttribute(handle, DWMWA_TEXT_COLOR, ref textColor, sizeof(int));
    }

    private void ShowError(string message, ErrorAction action)
    {
        void Apply()
        {
            errorAction = action;
            errorLabel.Text = message;
            retry.Enabled = true;
            errorPanel.Visible = true;
            errorPanel.BringToFront();
        }
        if (IsHandleCreated && InvokeRequired) BeginInvoke(new Action(Apply)); else Apply();
    }

    private void HideError() => errorPanel.Visible = false;

    private async Task OnRetryAsync()
    {
        var action = errorAction;
        retry.Enabled = false;
        if (action == ErrorAction.Restart)
        {
            try
            {
                Program.ReleaseSingleInstance();
                Process.Start(new ProcessStartInfo(Environment.ProcessPath!)
                {
                    UseShellExecute = false,
                    WorkingDirectory = AppContext.BaseDirectory
                });
                Close();
            }
            catch (Exception ex)
            {
                DiagnosticLog.Write("重启程序失败：" + ex);
                ShowError("重启程序失败：\n" + ex.Message + "\n\n请关闭程序后重新打开。", ErrorAction.Restart);
            }
            return;
        }

        if (action == ErrorAction.RetryInit)
        {
            HideError();
            await InitAsync();
            return;
        }

        HideError();
        try
        {
            webView.CoreWebView2?.Reload();
        }
        catch (Exception ex)
        {
            DiagnosticLog.Write("页面重新加载失败：" + ex);
            ShowError("网络异常，页面加载失败。\n请检查网络连接后点击“重试”。", ErrorAction.Reload);
        }
    }

    private static void OpenExternal(string url)
    {
        try
        {
            Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
        }
        catch
        {
        }
    }

    private static string DescribeUri(Uri uri)
    {
        try
        {
            if (uri.IsDefaultPort) return uri.Scheme + "://" + uri.Host;
            return uri.Scheme + "://" + uri.Host + ":" + uri.Port;
        }
        catch (Exception)
        {
            return "(无效地址)";
        }
    }

    private async Task InitAsync()
    {
        if (initPending || webViewReady) return;
        initPending = true;
        try
        {
            var env = environment ??= await CoreWebView2Environment.CreateAsync(Program.BundledRuntimeFolder(), AppPaths.ResolveDataDir());
            await webView.EnsureCoreWebView2Async(env);
            var core = webView.CoreWebView2 ?? throw new InvalidOperationException("WebView2 初始化失败。");
            environment = env;

            // 无菜单、无地址栏、无开发者工具，用户不能自行输入网址
            core.Settings.AreDefaultContextMenusEnabled = false;
            core.Settings.AreDevToolsEnabled = false;
            core.Settings.IsStatusBarEnabled = false;

            core.ProcessFailed += (_, e) =>
            {
                try
                {
                    DiagnosticLog.Write($"WebView2 进程失败：kind={e.ProcessFailedKind}，reason={e.Reason}，exitCode={e.ExitCode}");
                    if (e.ProcessFailedKind == CoreWebView2ProcessFailedKind.BrowserProcessExited)
                        ShowError("浏览器进程异常退出，请点击“重试”重新启动程序。", ErrorAction.Restart);
                    else
                        ShowError("页面渲染进程异常退出，请点击“重试”重新加载。", ErrorAction.Reload);
                }
                catch (Exception ex)
                {
                    DiagnosticLog.Write("处理 WebView2 进程失败事件时出错：" + ex);
                }
            };

            // 仅 deepseek.com 及其子域在窗口内打开，其余链接（含第三方登录、验证码）交给系统默认浏览器
            core.NavigationStarting += (_, e) =>
            {
                if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var uri)) return;

                if (uri.Scheme is "http" or "https")
                {
                    if (NavigationPolicy.IsInternalHost(uri)) return;
                    suppressedNavigationId = e.NavigationId;
                    e.Cancel = true;
                    OpenExternal(uri.ToString());
                }
                else if (uri.Scheme is "mailto" or "tel")
                {
                    suppressedNavigationId = e.NavigationId;
                    e.Cancel = true;
                    OpenExternal(uri.ToString());
                }
            };

            // 站内链接在当前窗口跳转；登录认证弹窗在内部窗口完成并共享会话；其余站外交给系统默认浏览器
            core.NewWindowRequested += async (_, e) =>
            {
                if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var uri))
                {
                    e.Handled = true;
                    return;
                }

                if (uri.Scheme is "http" or "https" && NavigationPolicy.IsAuthHost(uri))
                {
                    var deferral = e.GetDeferral();
                    var popup = new AuthWindow();
                    popup.Show(this);
                    try
                    {
                        e.NewWindow = await popup.InitAsync(env);
                    }
                    catch
                    {
                        popup.Close();
                    }
                    finally
                    {
                        e.Handled = true;
                        deferral.Complete();
                    }
                    return;
                }

                e.Handled = true;
                if (uri.Scheme is "http" or "https" && NavigationPolicy.IsInternalHost(uri))
                    core.Navigate(e.Uri);
                else if (uri.Scheme is "http" or "https" or "mailto" or "tel")
                    OpenExternal(e.Uri);
            };

            core.NavigationCompleted += (_, e) =>
            {
                ApplyIcon();
                if (suppressedNavigationId != 0 && e.NavigationId == suppressedNavigationId)
                {
                    suppressedNavigationId = 0;
                    HideError();
                    return;
                }
                if (!e.IsSuccess && webView.Source is { } src && NavigationPolicy.IsInternalHost(src))
                {
                    DiagnosticLog.Write($"页面加载失败：status={e.WebErrorStatus}，http={e.HttpStatusCode}，navigationId={e.NavigationId}，target={DescribeUri(src)}");
                    ShowError("网络异常，页面加载失败。\n请检查网络连接后点击“重试”。", ErrorAction.Reload);
                }
                else
                    HideError();
            };

            webViewReady = true;
            // 每次启动固定回到 chat.deepseek.com
            core.Navigate(HomeUrl);
        }
        catch (Exception ex)
        {
            DiagnosticLog.Write("WebView2 初始化失败：\r\n" + ex);
            if (webViewReady)
                ShowError("页面加载失败：\n" + ex.Message + "\n\n点击“重试”重新加载，或重启程序。", ErrorAction.Reload);
            else
                ShowError("WebView2 初始化失败：\n" + ex.Message + "\n\n点击“重试”重新加载，或重启程序。", ErrorAction.RetryInit);
        }
        finally
        {
            initPending = false;
        }
    }
}
