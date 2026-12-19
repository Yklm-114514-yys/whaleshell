using System.Diagnostics;
using System.IO.Compression;
using System.Reflection;

namespace WhaleShellSetup;

internal static class Program
{
    private const string AppExeName = "WhaleShell.exe";
    private const string LiteExeName = "WhaleShell-lite.exe";
    private const int RequiredDotNetMajor = 11;

    [STAThread]
    private static void Main()
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        var dir = AppContext.BaseDirectory;
        var appExe = ChooseAppExe(dir);
        var runtimeExe = Path.Combine(dir, "WebView2Runtime", "msedgewebview2.exe");

        // 环境已解压过：直接启动本体
        if (File.Exists(appExe) && File.Exists(runtimeExe))
        {
            Launch(appExe);
            RemoveSelf();
            return;
        }

        using var form = new ProgressForm(dir);
        Application.Run(form);

        if (!form.Succeeded)
        {
            MessageBox.Show(form.LastError ?? "解压失败，请重新下载后重试。", "WhaleShell",
                MessageBoxButtons.OK, MessageBoxIcon.Error);
            return;
        }

        Launch(ChooseAppExe(dir));
        RemoveSelf();
    }

    private static void Launch(string exe)
    {
        try
        {
            Process.Start(new ProcessStartInfo(exe)
            {
                UseShellExecute = true,
                WorkingDirectory = Path.GetDirectoryName(exe)
            });
        }
        catch
        {
        }
    }

    // 轻量版体积小、启动快，但依赖系统 .NET 桌面运行时；没装就用自带 NET 的版本
    private static string ChooseAppExe(string dir)
    {
        var full = Path.Combine(dir, AppExeName);
        var lite = Path.Combine(dir, LiteExeName);

        if (DesktopRuntimeInstalled(RequiredDotNetMajor))
            return File.Exists(lite) ? lite : full;
        return File.Exists(full) ? full : lite;
    }

    private static bool DesktopRuntimeInstalled(int major)
    {
        var root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
            "dotnet", "shared", "Microsoft.WindowsDesktop.App");
        if (!Directory.Exists(root)) return false;

        foreach (var path in Directory.GetDirectories(root))
        {
            if (Version.TryParse(Path.GetFileName(path).Split('-')[0], out var version) && version.Major >= major)
                return true;
        }
        return false;
    }

    // 引导程序的任务只有解压，启动本体后删除自己
    private static void RemoveSelf()
    {
        var self = Environment.ProcessPath;
        if (string.IsNullOrEmpty(self) || !File.Exists(self)) return;
        try
        {
            Process.Start(new ProcessStartInfo("cmd.exe", $"/c ping -n 3 127.0.0.1 >nul & del /f /q \"{self}\"")
            {
                CreateNoWindow = true,
                UseShellExecute = false
            });
        }
        catch
        {
        }
    }
}

internal sealed class ProgressForm : Form
{
    private readonly string targetDir;
    private readonly ProgressBar bar = new() { Minimum = 0, Maximum = 1000, Dock = DockStyle.Fill };
    private readonly Label percent = new() { Text = "0%", AutoSize = true, Anchor = AnchorStyles.Right };
    private readonly Label status = new() { Text = "正在解压运行环境…", AutoSize = true };
    private int lastPercent = -1;

    public bool Succeeded { get; private set; }
    public string? LastError { get; private set; }

    public ProgressForm(string targetDir)
    {
        this.targetDir = targetDir;
        Text = "WhaleShell";
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        ShowInTaskbar = true;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(440, 150);
        Font = new Font("Microsoft YaHei UI", 9F);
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
    }

    private void Start()
    {
        Task.Run(() =>
        {
            try
            {
                Extract();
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

    private void Extract()
    {
        using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("payload.zip")
                           ?? throw new InvalidOperationException("安装包内容缺失。");
        using var zip = new ZipArchive(stream, ZipArchiveMode.Read);

        long total = zip.Entries.Sum(e => e.Length);
        long done = 0;
        var buffer = new byte[81920];

        foreach (var entry in zip.Entries)
        {
            var target = Path.Combine(targetDir, entry.FullName);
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
