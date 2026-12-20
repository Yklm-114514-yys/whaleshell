using System.Diagnostics;
using System.IO.Compression;
using System.Reflection;

namespace WhaleShellSetup;

internal static class Program
{
    internal const string AppExeName = "WhaleShell.exe";
    internal const string LiteExeName = "WhaleShell-lite.exe";
    internal const int RequiredDotNetMajor = 11;
    private const string VersionFileName = "app_version.txt";

    [STAThread]
    private static void Main()
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        var installDir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "WhaleShell");
        var appExe = Path.Combine(installDir, AppExeName);
        var runtimeExe = Path.Combine(installDir, "WebView2Runtime", "msedgewebview2.exe");
        var version = typeof(Program).Assembly.GetName().Version?.ToString() ?? "0.0.0.0";

        // 已经装好同版本：询问覆盖安装还是直接启动；从原生前置引导选了「覆盖安装」时跳过询问
        if (IsInstalled(installDir, appExe, runtimeExe, version))
        {
            bool overwrite = Environment.GetEnvironmentVariable("WHALESHELL_OVERWRITE") == "1";
            if (!overwrite)
            {
                var choice = WhaleShell.NoticeDialog.AskCustom("WhaleShell — 已安装",
                    "WhaleShell 已安装到：\n" + installDir +
                    "\n\n点击“覆盖安装”重新安装（保留 data 数据）；点击“直接启动”打开已安装的程序。",
                    ("覆盖安装", DialogResult.Yes), ("直接启动", DialogResult.No));
                if (choice != DialogResult.Yes)
                {
                    Launch(appExe, installDir, consentGranted: false);
                    return;
                }
            }
            // 覆盖安装：继续走下面的安装流程
        }

        // 首次安装：先弹条款，同意后再确认一次要安装的内容；任一步拒绝即退出，不写任何文件
        bool consented = ConsentAccepted(installDir);
        if (!consented)
        {
            using var consent = new WhaleShell.ConsentForm(Icon.ExtractAssociatedIcon(Environment.ProcessPath!));
            if (consent.ShowDialog() != DialogResult.Yes) return;
            consented = true;
        }

        if (!ConfirmInstall(installDir)) return;

        using var form = new InstallForm(installDir, version);
        Application.Run(form);

        if (!form.Succeeded)
        {
            WhaleShell.NoticeDialog.Ask("WhaleShell",
                form.LastError ?? "安装失败，请重新下载后重试。", MessageBoxButtons.OK);
            return;
        }

        // 安装成功：桌面只留快捷方式，安装包自身清掉（从 %TEMP% 缓存副本运行的除外，由原生前置引导清理）
        WhaleShell.ShellHelper.CreateDesktopShortcut(appExe);
        string selfPath = Environment.ProcessPath ?? "";
        if (!string.IsNullOrEmpty(selfPath) &&
            !selfPath.StartsWith(installDir + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase))
        {
            WhaleShell.ShellHelper.DeleteFileLater(selfPath);
        }

        if (!Launch(appExe, installDir, consented))
            WhaleShell.NoticeDialog.Ask("WhaleShell",
                "WhaleShell 已安装到 " + installDir + "，但启动失败，请手动运行其中的 WhaleShell.exe。",
                MessageBoxButtons.OK);
    }

    // 与托管端判定一致：本次已同意（环境变量），或安装目录里留有同意标记
    private static bool ConsentAccepted(string installDir) =>
        Environment.GetEnvironmentVariable("WHALESHELL_CONSENT_GRANTED") == "1" ||
        File.Exists(Path.Combine(installDir, "data", "agreement_accepted"));

    // 解压前的二次确认：写清楚装到哪、占多大、要不要联网
    private static bool ConfirmInstall(string installDir)
    {
        long bytes = PayloadBytes();
        string message =
            "即将把 WhaleShell 安装到：\n" + installDir + "\n\n" +
            "该版本自带运行环境，解压后约占用 " + (bytes / 1048576) + " MB 磁盘空间，安装完成后会自动启动。\n" +
            "安装内容全部来自本 exe 自带的数据，安装过程不联网。\n\n" +
            "点击“确定”开始安装；点击“取消”退出，不会写入任何文件。";
        return WhaleShell.NoticeDialog.Ask("WhaleShell — 确认安装", message, MessageBoxButtons.OKCancel) == DialogResult.OK;
    }

    internal static Stream OpenPayload() =>
        Assembly.GetExecutingAssembly().GetManifestResourceStream("payload.zip")
        ?? throw new InvalidOperationException("安装包内容缺失。");

    // 系统已有 .NET 11 桌面运行时且包里带了轻量本体时，只解压轻量本体
    internal static string WantedExe(ZipArchive zip)
    {
        bool useLite = DesktopRuntimeInstalled(RequiredDotNetMajor) &&
                       zip.Entries.Any(e => IsRootExeEntry(e, out var name) && name.Equals(LiteExeName, StringComparison.OrdinalIgnoreCase));
        return useLite ? LiteExeName : AppExeName;
    }

    internal static long PayloadBytes()
    {
        using var stream = OpenPayload();
        using var zip = new ZipArchive(stream, ZipArchiveMode.Read);
        string wanted = WantedExe(zip);
        long total = 0;
        foreach (var entry in zip.Entries)
        {
            if (IsRootExeEntry(entry, out var name) && !name.Equals(wanted, StringComparison.OrdinalIgnoreCase))
                continue;
            total += entry.Length;
        }
        return total;
    }

    // 只认压缩包根目录下的 WhaleShell.exe / WhaleShell-lite.exe
    internal static bool IsRootExeEntry(ZipArchiveEntry entry, out string name)
    {
        string full = entry.FullName.Replace('\\', '/');
        name = "";
        if (full.IndexOf('/') >= 0) return false;
        name = full;
        return name.Equals(AppExeName, StringComparison.OrdinalIgnoreCase) ||
               name.Equals(LiteExeName, StringComparison.OrdinalIgnoreCase);
    }

    internal static bool DesktopRuntimeInstalled(int major)
    {
        var root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
            "dotnet", "shared", "Microsoft.WindowsDesktop.App");
        if (!Directory.Exists(root)) return false;

        foreach (var path in Directory.GetDirectories(root))
        {
            if (Version.TryParse(Path.GetFileName(path).Split('-')[0], out var version) && version.Major == major)
                return true;
        }
        return false;
    }

    // 版本号相同也可能是旧构建：app_version.txt 里同时记录本体大小，大小不符就重装
    private static bool IsInstalled(string installDir, string appExe, string runtimeExe, string version)
    {
        if (!File.Exists(appExe) || !File.Exists(runtimeExe)) return false;
        var versionFile = Path.Combine(installDir, VersionFileName);
        try
        {
            if (!File.Exists(versionFile)) return false;
            var parts = File.ReadAllText(versionFile).Trim().Split('|');
            if (parts.Length != 2 || parts[0] != version) return false;
            return long.TryParse(parts[1], out var size) && new FileInfo(appExe).Length == size;
        }
        catch (Exception)
        {
            return false;
        }
    }

    private static bool Launch(string exe, string workingDir, bool consentGranted)
    {
        try
        {
            var info = new ProcessStartInfo(exe)
            {
                UseShellExecute = false,
                WorkingDirectory = workingDir
            };
            // 本次已同意条款，告诉本体别再弹一次；本体随后会自己写入同意标记
            if (consentGranted) info.Environment["WHALESHELL_CONSENT_GRANTED"] = "1";
            Process.Start(info);
            return true;
        }
        catch (Exception)
        {
            return false;
        }
    }
}

internal sealed class InstallForm : Form
{
    private readonly string installDir;
    private readonly string version;
    private readonly ProgressBar bar = new() { Minimum = 0, Maximum = 1000, Dock = DockStyle.Fill };
    private readonly Label percent = new() { Text = "0%", AutoSize = true, Anchor = AnchorStyles.Right };
    private readonly Label status = new() { Text = "正在安装 WhaleShell…", AutoSize = true };
    private int lastPercent = -1;

    public bool Succeeded { get; private set; }
    public string? LastError { get; private set; }

    public InstallForm(string installDir, string version)
    {
        this.installDir = installDir;
        this.version = version;
        Text = "WhaleShell";
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        ShowInTaskbar = true;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(440, 150);
        Font = new Font("Microsoft YaHei UI", 9F);
        BackColor = SystemColors.Control;
        ForeColor = SystemColors.ControlText;
        DoubleBuffered = true;
        Icon = Icon.ExtractAssociatedIcon(Environment.ProcessPath!);

        var body = new Panel { Dock = DockStyle.Fill, Padding = new Padding(20) };
        var layout = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 2, RowCount = 3 };
        layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 34));
        layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        layout.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
        layout.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));

        var barHost = new Panel { Dock = DockStyle.Fill, Padding = new Padding(0, 6, 0, 6) };
        barHost.Controls.Add(bar);

        layout.Controls.Add(status, 0, 0);
        layout.SetColumnSpan(status, 2);
        layout.Controls.Add(barHost, 0, 1);
        layout.Controls.Add(percent, 1, 2);
        body.Controls.Add(layout);
        Controls.Add(body);

        Load += (_, _) => Start();
        // 显示时立即完整重绘
        Shown += (_, _) =>
        {
            Refresh();
            Update();
        };
    }

    private void Start()
    {
        Task.Run(() =>
        {
            try
            {
                Install();
                Succeeded = true;
            }
            catch (Exception ex)
            {
                LastError = ex.Message;
                Succeeded = false;
            }
            finally
            {
                if (!IsDisposed) BeginInvoke(new Action(Close));
            }
        });
    }

    private void Install()
    {
        Directory.CreateDirectory(installDir);
        var staging = Path.Combine(installDir, "staging-" + Guid.NewGuid().ToString("N"));
        try
        {
            Directory.CreateDirectory(staging);
            ExtractPayload(staging);

            try
            {
                var runtimeDest = Path.Combine(installDir, "WebView2Runtime");
                if (Directory.Exists(runtimeDest)) Directory.Delete(runtimeDest, true);
                Directory.Move(Path.Combine(staging, "WebView2Runtime"), runtimeDest);
                var installedExe = Path.Combine(installDir, Program.AppExeName);
                File.Copy(Path.Combine(staging, Program.AppExeName), installedExe, true);
                File.WriteAllText(Path.Combine(installDir, "app_version.txt"), version + "|" + new FileInfo(installedExe).Length);
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                throw new InvalidOperationException("写入安装文件失败，请先关闭正在运行的 WhaleShell 后重试。\n" + ex.Message, ex);
            }
        }
        finally
        {
            try
            {
                if (Directory.Exists(staging)) Directory.Delete(staging, true);
            }
            catch (Exception)
            {
            }
        }
    }

    private void ExtractPayload(string staging)
    {
        using var stream = Program.OpenPayload();
        using var zip = new ZipArchive(stream, ZipArchiveMode.Read);

        string wantedExe = Program.WantedExe(zip);
        long total = Program.PayloadBytes();

        long done = 0;
        var buffer = new byte[81920];
        foreach (var entry in zip.Entries)
        {
            string relative = entry.FullName;
            if (Program.IsRootExeEntry(entry, out var exeName))
            {
                if (!exeName.Equals(wantedExe, StringComparison.OrdinalIgnoreCase)) continue;
                relative = Program.AppExeName;
            }

            var target = Path.Combine(staging, relative);
            if (entry.FullName.EndsWith('/') || entry.FullName.EndsWith('\\'))
            {
                Directory.CreateDirectory(target);
                continue;
            }

            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            using var input = entry.Open();
            using var output = File.Create(target);
            int read;
            while ((read = input.Read(buffer, 0, buffer.Length)) > 0)
            {
                output.Write(buffer, 0, read);
                done += read;
                Report(total == 0 ? 1000 : (int)(done * 1000 / total));
            }
        }
    }

    private void Report(int value)
    {
        if (IsDisposed || !IsHandleCreated) return;
        var p = value / 10;
        if (p == lastPercent) return;
        lastPercent = p;
        BeginInvoke(new Action(() =>
        {
            bar.Value = Math.Clamp(value, 0, 1000);
            percent.Text = $"{p}%";
        }));
    }
}
