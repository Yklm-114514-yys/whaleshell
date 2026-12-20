using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace WhaleShell;

internal static class Program
{
    private const string AppName = "WhaleShell";

    [STAThread]
    private static void Main()
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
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
        if (!AppPaths.MarkerExists())
        {
            var dataDir = AppPaths.ResolveDataDir();
            File.WriteAllText(Path.Combine(dataDir, "agreement_accepted"), DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss"));
        }

        // 登记「已安装的应用」卸载项并释放卸载器（四版本统一）
        InstallRegistration.Ensure();

        Application.Run(new MainForm());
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

    // 单文件本体从别处运行（例如桌面上的 WhaleShell-1.1.0-selfcontained.exe）：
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

        var version = typeof(Program).Assembly.GetName().Version ?? new Version(1, 1, 0);
        try
        {
            File.WriteAllText(Path.Combine(installRoot, "app_version.txt"),
                version + "|" + new FileInfo(appExe).Length);
            string dataDir = Path.Combine(installRoot, "data");
            Directory.CreateDirectory(dataDir);
            string marker = Path.Combine(dataDir, "agreement_accepted");
            if (!File.Exists(marker)) File.WriteAllText(marker, DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss"));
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

    // 自带运行时目录：只有目录里的 WebView2 确实可用时才采用，否则交给系统运行时，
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
    // 由原生引导设定的基目录优先：托管 exe 释放到 LocalAppData 时，data 仍落在原生 exe 同级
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

    public static bool MarkerExists() =>
        File.Exists(Path.Combine(ExeData, "agreement_accepted")) ||
        File.Exists(Path.Combine(FallbackData, "agreement_accepted"));

    // 原生引导缺 .NET 时已弹过条款并得到同意，用环境变量告知，避免同一次启动重复弹窗
    public static bool ConsentAccepted() =>
        Environment.GetEnvironmentVariable("WHALESHELL_CONSENT_GRANTED") == "1" || MarkerExists();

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

    public async Task<CoreWebView2> InitAsync(CoreWebView2Environment environment)
    {
        await webView.EnsureCoreWebView2Async(environment);
        var core = webView.CoreWebView2 ?? throw new InvalidOperationException("WebView2 初始化失败。");
        core.Settings.AreDefaultContextMenusEnabled = false;
        core.Settings.AreDevToolsEnabled = false;
        core.Settings.IsStatusBarEnabled = false;

        // 认证页调用 window.close() 时（登录完成或用户取消），关掉弹窗
        core.WindowCloseRequested += (_, _) => Close();

        // 弹窗里再弹窗的流程，一律在当前弹窗内跳转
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

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessage(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam);

    private readonly WebView2 webView = new() { Dock = DockStyle.Fill };
    private readonly Icon appIcon = AppIcon.Load();
    private readonly Panel errorPanel;
    private bool applyingIcon;
    private bool suppressError;

    public MainForm()
    {
        Icon = appIcon;
        Text = AppTitle;
        Width = 1280;
        Height = 860;
        WindowState = FormWindowState.Maximized;
        StartPosition = FormStartPosition.CenterScreen;

        errorPanel = new Panel { Dock = DockStyle.Fill, BackColor = Color.White, Visible = false };
        var errorLabel = new Label
        {
            Text = "网络异常，页面加载失败。\n请检查网络连接后点击“重试”。",
            Dock = DockStyle.Fill,
            TextAlign = ContentAlignment.MiddleCenter,
            Font = new Font("Microsoft YaHei UI", 11F)
        };
        var retry = new Button { Text = "重试", Size = new Size(120, 36) };
        retry.Click += (_, _) =>
        {
            HideError();
            webView.CoreWebView2?.Reload();
        };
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

    private void ShowError() => errorPanel.Visible = true;
    private void HideError() => errorPanel.Visible = false;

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

    // deepseek.com 及其子域（含登录、手机号验证页）留在窗口内，其余站外一律交给系统浏览器
    private static bool IsInternalHost(Uri uri) =>
        uri.Host.Equals("deepseek.com", StringComparison.OrdinalIgnoreCase) ||
        uri.Host.EndsWith(".deepseek.com", StringComparison.OrdinalIgnoreCase);

    // 第三方登录认证页：留在内部弹窗完成，和主窗口共享同一份 Cookie
    private static readonly string[] AuthHosts =
    {
        "appleid.apple.com", "idmsa.apple.com",
        "accounts.google.com",
        "login.microsoftonline.com", "login.live.com",
        "github.com",
        "open.weixin.qq.com", "open.weibo.com", "graph.qq.com"
    };

    private static bool IsAuthHost(Uri uri)
    {
        foreach (var host in AuthHosts)
        {
            if (uri.Host.Equals(host, StringComparison.OrdinalIgnoreCase) ||
                uri.Host.EndsWith("." + host, StringComparison.OrdinalIgnoreCase))
                return true;
        }
        return false;
    }

    private async Task InitAsync()
    {
        var env = await CoreWebView2Environment.CreateAsync(Program.BundledRuntimeFolder(), AppPaths.ResolveDataDir());
        await webView.EnsureCoreWebView2Async(env);
        var core = webView.CoreWebView2;

        // 无菜单、无地址栏、无开发者工具，用户不能自行输入网址
        core.Settings.AreDefaultContextMenusEnabled = false;
        core.Settings.AreDevToolsEnabled = false;
        core.Settings.IsStatusBarEnabled = false;

        // 仅 deepseek.com 及其子域在窗口内打开，其余链接（含第三方登录、验证码）交给系统默认浏览器
        core.NavigationStarting += (_, e) =>
        {
            if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var uri)) return;

            if (uri.Scheme is "http" or "https")
            {
                if (IsInternalHost(uri)) return;
                suppressError = true;
                e.Cancel = true;
                OpenExternal(uri.ToString());
            }
            else if (uri.Scheme is "mailto" or "tel")
            {
                suppressError = true;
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

            if (uri.Scheme is "http" or "https" && IsAuthHost(uri))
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
            if (uri.Scheme is "http" or "https" && IsInternalHost(uri))
                core.Navigate(e.Uri);
            else if (uri.Scheme is "http" or "https" or "mailto" or "tel")
                OpenExternal(e.Uri);
        };

        core.NavigationCompleted += (_, e) =>
        {
            ApplyIcon();
            if (suppressError)
            {
                suppressError = false;
                HideError();
                return;
            }
            if (!e.IsSuccess && webView.Source is { } src && IsInternalHost(src))
                ShowError();
            else
                HideError();
        };

        // 每次启动固定回到 chat.deepseek.com
        core.Navigate(HomeUrl);
    }
}
