using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace WhaleShell;

internal static class Program
{
    private const string AppName = "WhaleShell";
    internal const string RuntimeUrl = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
    internal const string ReleaseUrl = "https://github.com/Yklm-114514-yys/whaleshell/releases/latest";

    [STAThread]
    private static void Main()
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        var browserFolder = BundledRuntimeFolder();

        // WebView2 运行时缺失时给可读提示，并给出两条下载路径
        try
        {
            CoreWebView2Environment.GetAvailableBrowserVersionString(browserFolder);
        }
        catch (Exception)
        {
            using var missing = new MissingRuntimeForm();
            missing.ShowDialog();
            return;
        }

        // 首次启动：未同意过条款就弹免责声明；拒绝则退出，不建 data、不写标记，下次仍会弹出
        if (!AppPaths.MarkerExists())
        {
            using var consent = new ConsentForm();
            if (consent.ShowDialog() != DialogResult.Yes) return;

            var dataDir = AppPaths.ResolveDataDir();
            File.WriteAllText(Path.Combine(dataDir, "agreement_accepted"), DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss"));
        }

        Application.Run(new MainForm());
    }

    public static string? BundledRuntimeFolder()
    {
        var dir = Path.Combine(AppContext.BaseDirectory, "WebView2Runtime");
        return File.Exists(Path.Combine(dir, "msedgewebview2.exe")) ? dir : null;
    }
}

internal sealed class MissingRuntimeForm : Form
{
    public MissingRuntimeForm()
    {
        Text = "WhaleShell";
        Icon = AppIcon.Load();
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(660, 330);
        Font = new Font("Microsoft YaHei UI", 9F);

        var title = new Label
        {
            Text = "缺少运行环境：Microsoft Edge WebView2 运行时",
            Font = new Font("Microsoft YaHei UI", 12F, FontStyle.Bold),
            AutoSize = true,
            Location = new Point(24, 22)
        };

        var body = new Label
        {
            Text = "程序依靠该运行时显示网页。可以选择下面任一方式继续：",
            AutoSize = true,
            Location = new Point(24, 62)
        };

        var official = new LinkLabel
        {
            Text = "① 安装官方 WebView2 运行时（装好后重新打开本程序）",
            AutoSize = true,
            Location = new Point(40, 100)
        };
        official.LinkClicked += (_, _) => Open(Program.RuntimeUrl);

        var bundled = new LinkLabel
        {
            Text = "② 下载自带运行时的 WhaleShell 完整包（免安装，解压即用）",
            AutoSize = true,
            Location = new Point(40, 136)
        };
        bundled.LinkClicked += (_, _) => Open(Program.ReleaseUrl);

        var hint = new Label
        {
            Text = "页面中文件名含 webview 或 allinone 的就是自带运行时的版本。",
            ForeColor = SystemColors.GrayText,
            AutoSize = true,
            Location = new Point(40, 176)
        };

        var close = new Button
        {
            Text = "关闭",
            Size = new Size(110, 34),
            Location = new Point(ClientSize.Width - 134, ClientSize.Height - 56)
        };
        close.Click += (_, _) => Close();

        Controls.AddRange(new Control[] { title, body, official, bundled, hint, close });
        AcceptButton = close;
        CancelButton = close;
    }

    private static void Open(string url)
    {
        try
        {
            Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
        }
        catch
        {
        }
    }
}

internal static class AppPaths
{
    private static readonly string ExeData = Path.Combine(AppContext.BaseDirectory, "data");

    private static string FallbackData => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "WhaleShell", "data");

    public static bool MarkerExists() =>
        File.Exists(Path.Combine(ExeData, "agreement_accepted")) ||
        File.Exists(Path.Combine(FallbackData, "agreement_accepted"));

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

internal sealed class ConsentForm : Form
{
    private const string Terms = """
        【免责声明与法律条款】

        WhaleShell（以下简称“本程序”）是一款第三方网页窗口容器。

        一、软件性质
        1. 本程序仅提供访问指定网页（https://chat.deepseek.com）的窗口入口，与网页服务提供方无任何关联，不代表、不隶属于其官方。
        2. 本程序不提供、不存储、不生成任何人工智能内容。
        3. 本程序不修改、不注入、不拦截目标网页的代码、界面与通信内容。

        二、个人信息与数据
        1. 本程序不向开发者服务器上传或收集您的对话内容、账号信息与个人信息。
        2. 为保持登录状态，本程序会在本地 data 文件夹保存目标网页产生的 cookie、localStorage 等数据，仅用于本地登录会话。
        3. data 文件夹仅在您点击“允许”后创建；点击“拒绝”不会生成本地数据目录。
        4. data 文件夹可能包含登录会话凭据，请勿随意分享；在共用设备上使用后，请删除该文件夹并退出账号。
        5. 若程序所在目录不可写，数据将保存到 %LOCALAPPDATA%\WhaleShell\data。
        6. 对话内容、账号信息等由目标网页服务提供方处理，适用其服务条款与隐私政策。

        三、法律依据与用户义务
        依据《中华人民共和国网络安全法》《中华人民共和国数据安全法》《中华人民共和国个人信息保护法》《中华人民共和国未成年人保护法》《互联网信息服务管理办法》《生成式人工智能服务管理暂行办法》等法律法规：
        1. 您不得利用本程序从事危害国家安全、泄露国家秘密、破坏社会稳定的活动；
        2. 您不得发布、输入、传播违法信息，不得侵害他人合法权益；
        3. 您不得利用本程序侵犯他人知识产权、隐私权、名誉权等人格权益；
        4. 您应同时遵守目标网页服务提供方的服务条款，不得批量账号共享、自动化抓取、逆向工程或绕过安全验证；
        5. 未成年人应在监护人同意和指导下使用。

        四、风险与责任
        1. 第三方服务可能变更、中断或停止，本程序不对因此产生的任何损失承担责任；
        2. 因您违反法律法规或本声明造成的后果，由您自行承担；
        3. 依据《中华人民共和国民法典》相关规定，本声明不免除法律强制规定不得免除的责任。

        五、商标声明
        本程序中提及的第三方名称、商标仅用于指明访问入口，相关权利归原权利人所有。

        六、确认
        点击“允许”即表示您已阅读、理解并同意以上条款；点击“拒绝”本程序将不会运行，且不计入启动次数，下次启动将再次显示本声明。
        """;

    public ConsentForm()
    {
        Text = "免责声明与法律条款";
        Icon = AppIcon.Load();
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        ShowInTaskbar = false;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(800, 660);
        Font = new Font("Microsoft YaHei UI", 9F);

        var body = new RichTextBox
        {
            Text = Terms,
            ReadOnly = true,
            Dock = DockStyle.Fill,
            BorderStyle = BorderStyle.None,
            BackColor = SystemColors.Window,
            DetectUrls = false,
            ScrollBars = RichTextBoxScrollBars.Vertical
        };

        var buttons = new FlowLayoutPanel
        {
            Dock = DockStyle.Bottom,
            FlowDirection = FlowDirection.RightToLeft,
            Height = 56,
            Padding = new Padding(8)
        };
        var deny = new Button { Text = "拒绝", Size = new Size(110, 34), DialogResult = DialogResult.No };
        var allow = new Button { Text = "允许", Size = new Size(110, 34), DialogResult = DialogResult.Yes };
        buttons.Controls.Add(deny);
        buttons.Controls.Add(allow);

        var title = new Label
        {
            Text = "免责声明与法律条款",
            Font = new Font("Microsoft YaHei UI", 12F, FontStyle.Bold),
            Dock = DockStyle.Top,
            Height = 40,
            Padding = new Padding(4, 8, 0, 0)
        };

        var container = new Panel { Dock = DockStyle.Fill, Padding = new Padding(16) };
        container.Controls.Add(body);
        container.Controls.Add(buttons);
        container.Controls.Add(title);
        Controls.Add(container);

        AcceptButton = allow;
        CancelButton = deny;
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
        if (IsInternalHost(uri)) return true;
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
