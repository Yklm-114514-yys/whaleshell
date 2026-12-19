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

        // 已经装好同版本：直接启动，不再解压；本 exe 保留作为启动入口
        if (IsInstalled(installDir, appExe, runtimeExe, version))
        {
            Launch(appExe, installDir);
            return;
        }

        using var form = new InstallForm(installDir, version);
        Application.Run(form);

        if (!form.Succeeded)
        {
            MessageBox.Show(form.LastError ?? "安装失败，请重新下载后重试。", "WhaleShell",
                MessageBoxButtons.OK, MessageBoxIcon.Error);
            return;
        }

        if (!Launch(appExe, installDir))
            MessageBox.Show("WhaleShell 已安装到 " + installDir + "，但启动失败，请手动运行其中的 WhaleShell.exe。",
                "WhaleShell", MessageBoxButtons.OK, MessageBoxIcon.Warning);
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

    private static bool IsInstalled(string installDir, string appExe, string runtimeExe, string version)
    {
        if (!File.Exists(appExe) || !File.Exists(runtimeExe)) return false;
        var versionFile = Path.Combine(installDir, VersionFileName);
        try
        {
            return File.Exists(versionFile) && File.ReadAllText(versionFile).Trim() == version;
        }
        catch (Exception)
        {
            return false;
        }
    }

    private static bool Launch(string exe, string workingDir)
    {
        try
        {
            Process.Start(new ProcessStartInfo(exe)
            {
                UseShellExecute = true,
                WorkingDirectory = workingDir
            });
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
                File.Copy(Path.Combine(staging, Program.AppExeName), Path.Combine(installDir, Program.AppExeName), true);
                File.WriteAllText(Path.Combine(installDir, "app_version.txt"), version);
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
        using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("payload.zip")
                           ?? throw new InvalidOperationException("安装包内容缺失。");
        using var zip = new ZipArchive(stream, ZipArchiveMode.Read);

        bool useLite = Program.DesktopRuntimeInstalled(Program.RequiredDotNetMajor) &&
                       zip.Entries.Any(e => IsRootEntry(e, Program.LiteExeName));
        string wantedExe = useLite ? Program.LiteExeName : Program.AppExeName;

        long total = 0;
        foreach (var entry in zip.Entries)
        {
            if (IsRootExeEntry(entry, out var exeName) && !exeName.Equals(wantedExe, StringComparison.OrdinalIgnoreCase))
                continue;
            total += entry.Length;
        }

        long done = 0;
        var buffer = new byte[81920];
        foreach (var entry in zip.Entries)
        {
            string relative = entry.FullName;
            if (IsRootExeEntry(entry, out var exeName))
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

    // 只认压缩包根目录下的 WhaleShell.exe / WhaleShell-lite.exe
    private static bool IsRootExeEntry(ZipArchiveEntry entry, out string name)
    {
        string full = entry.FullName.Replace('\\', '/');
        name = "";
        if (full.IndexOf('/') >= 0) return false;
        name = full;
        return name.Equals(Program.AppExeName, StringComparison.OrdinalIgnoreCase) ||
               name.Equals(Program.LiteExeName, StringComparison.OrdinalIgnoreCase);
    }

    private static bool IsRootEntry(ZipArchiveEntry entry, string expected)
    {
        return IsRootExeEntry(entry, out var name) && name.Equals(expected, StringComparison.OrdinalIgnoreCase);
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
