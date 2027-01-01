using System.ComponentModel;
using System.Diagnostics;
using System.Net;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using Microsoft.Web.WebView2.Core;

namespace WhaleShell;

internal sealed class DownloadStats
{
    public long Downloaded;
    public long Total;
}

internal static class FileVerifier
{
    [StructLayout(LayoutKind.Sequential)]
    private struct WinTrustFileInfo
    {
        public int cbStruct;
        public IntPtr pcwszFilePath;
        public IntPtr hFile;
        public IntPtr pgKnownSubject;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WinTrustData
    {
        public int cbStruct;
        public IntPtr pPolicyCallbackData;
        public IntPtr pSIPClientData;
        public int dwUIChoice;
        public int fdwRevocationChecks;
        public int dwUnionChoice;
        public IntPtr pFile;
        public int dwStateAction;
        public IntPtr hWVTStateData;
        public IntPtr pwszURLReference;
        public int dwProvFlags;
        public int dwUIContext;
        public IntPtr pSignatureSettings;
    }

    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern int WinVerifyTrust(IntPtr hwnd, ref Guid pgActionID, ref WinTrustData pWVTData);

    public static bool IsMicrosoftSigned(string path, out string reason)
    {
        try
        {
#pragma warning disable SYSLIB0057
            var cert = X509Certificate.CreateFromSignedFile(path);
#pragma warning restore SYSLIB0057
            if (!cert.Subject.Contains("Microsoft Corporation", StringComparison.OrdinalIgnoreCase))
            {
                reason = "数字签名不是 Microsoft Corporation";
                return false;
            }
        }
        catch (Exception)
        {
            reason = "数字签名不是 Microsoft Corporation";
            return false;
        }

        int result = TrustVerified(path);
        reason = result == 0 ? "" : DescribeTrustError(result);
        return result == 0;
    }

    private static int TrustVerified(string path)
    {
        var action = new Guid("00AAC56B-CD44-11D0-8CC2-00C04FC295EE");
        IntPtr pathPtr = Marshal.StringToHGlobalUni(path);
        int fileInfoSize = Marshal.SizeOf<WinTrustFileInfo>();
        IntPtr fileInfoPtr = Marshal.AllocHGlobal(fileInfoSize);
        try
        {
            var fileInfo = new WinTrustFileInfo { cbStruct = fileInfoSize, pcwszFilePath = pathPtr };
            Marshal.StructureToPtr(fileInfo, fileInfoPtr, false);
            var data = new WinTrustData
            {
                cbStruct = Marshal.SizeOf<WinTrustData>(),
                dwUIChoice = 2,          // WTD_UI_NONE
                fdwRevocationChecks = 1, // WTD_REVOKE_WHOLECHAIN
                dwUnionChoice = 1,       // WTD_CHOICE_FILE
                pFile = fileInfoPtr,
                dwStateAction = 1        // WTD_STATEACTION_VERIFY
            };
            int result = WinVerifyTrust(IntPtr.Zero, ref action, ref data);
            data.dwStateAction = 2;      // WTD_STATEACTION_CLOSE
            WinVerifyTrust(IntPtr.Zero, ref action, ref data);
            return result;
        }
        finally
        {
            Marshal.FreeHGlobal(fileInfoPtr);
            Marshal.FreeHGlobal(pathPtr);
        }
    }

    private static string DescribeTrustError(int result) => (uint)result switch
    {
        0x800B0100 => "数字签名缺少有效签名",
        0x800B0101 => "数字签名证书已过期",
        0x800B0004 => "数字签名主体不受信任",
        0x800B0109 => "数字签名证书根不受信任",
        0x800B010A => "数字签名证书链无效",
        0x800B010C => "数字签名证书已吊销",
        0x800B010D => "数字签名证书来自测试根",
        0x800B010E or 0x80092012 or 0x80092013 =>
            "无法校验证书吊销状态（可能因无法连接证书吊销服务器，请检查网络后重试）",
        0x800B0111 => "数字签名证书被明确拒绝",
        0x80096010 => "数字签名内容已损坏",
        _ => "数字签名无效或不受信任（错误码 0x" + ((uint)result).ToString("X8") + "）"
    };
}

internal static class Downloader
{
    private const int SegmentCount = 4;
    private const int MaxAttempts = 3;
    private const int BufferSize = 64 * 1024;
    private static readonly TimeSpan HeaderTimeout = TimeSpan.FromSeconds(30);
    private static readonly TimeSpan ReadTimeout = TimeSpan.FromSeconds(20);
    private static readonly TimeSpan ConnectTimeout = TimeSpan.FromSeconds(15);

    private readonly record struct ProbeResult(string FinalUrl, long Total, bool RangeSupported);

    public static async Task<string> DownloadAsync(string url, long minSize, DownloadStats stats, CancellationToken ct)
    {
        string dir = Path.Combine(Path.GetTempPath(), "WhaleShell", "downloads", Guid.NewGuid().ToString("N"));
        string path = Path.Combine(dir, "installer.exe");
        try
        {
            Directory.CreateDirectory(dir);
            using var handler = new SocketsHttpHandler
            {
                AllowAutoRedirect = false,
                AutomaticDecompression = DecompressionMethods.None,
                ConnectTimeout = ConnectTimeout,
                MaxConnectionsPerServer = SegmentCount + 2
            };
            using var client = new HttpClient(handler) { Timeout = Timeout.InfiniteTimeSpan };
            client.DefaultRequestHeaders.TryAddWithoutValidation("User-Agent", AppInfo.UserAgent);

            var probe = await ProbeAsync(client, url, ct).ConfigureAwait(false);
            stats.Total = probe.Total;
            if (probe.Total <= 0) throw new InvalidDataException("无法确定安装包大小。");

            if (probe.RangeSupported && probe.Total >= 1024 * 1024)
                await DownloadSegmentedAsync(client, probe.FinalUrl, probe.Total, path, stats, ct).ConfigureAwait(false);
            else
                await DownloadSingleAsync(client, probe.FinalUrl, probe.Total, path, stats, ct).ConfigureAwait(false);

            long length = new FileInfo(path).Length;
            if (length != probe.Total) throw new InvalidDataException($"下载文件大小不符（{length} / {probe.Total}）。");
            if (minSize > 0 && length < minSize) throw new InvalidDataException("下载文件大小异常。");
            return path;
        }
        catch
        {
            Cleanup(path);
            throw;
        }
    }

    public static void Cleanup(string path)
    {
        try
        {
            string? dir = Path.GetDirectoryName(path);
            if (!string.IsNullOrEmpty(dir) && Directory.Exists(dir)) Directory.Delete(dir, true);
        }
        catch (Exception)
        {
        }
    }

    public static void Verify(string path, string? expectedSha512, long minSize, bool requireMicrosoftSignature)
    {
        var info = new FileInfo(path);
        if (!info.Exists) throw new InvalidDataException("下载文件不存在。");
        if (minSize > 0 && info.Length < minSize) throw new InvalidDataException("安装包体积异常。");
        if (!string.IsNullOrEmpty(expectedSha512))
        {
            using var fs = File.OpenRead(path);
            string actual = Convert.ToHexString(SHA512.HashData(fs));
            if (!actual.Equals(expectedSha512, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("安装包 SHA512 校验失败。");
        }
        if (requireMicrosoftSignature && !FileVerifier.IsMicrosoftSigned(path, out string reason))
        {
            DiagnosticLog.Write("安装包数字签名校验失败：" + reason);
            throw new InvalidDataException("安装包数字签名校验失败：" + reason);
        }
    }

    private static async Task<ProbeResult> ProbeAsync(HttpClient client, string url, CancellationToken ct)
    {
        Exception? last = null;
        for (int attempt = 1; attempt <= MaxAttempts; attempt++)
        {
            try
            {
                string current = url;
                for (int hop = 0; hop <= 6; hop++)
                {
                    using var req = new HttpRequestMessage(HttpMethod.Get, current);
                    req.Headers.TryAddWithoutValidation("Range", "bytes=0-0");
                    using var timeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
                    timeout.CancelAfter(HeaderTimeout);
                    using var resp = await client.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, timeout.Token).ConfigureAwait(false);
                    int code = (int)resp.StatusCode;
                    if (code is 301 or 302 or 303 or 307 or 308)
                    {
                        var loc = resp.Headers.Location ?? throw new IOException("重定向缺少地址。");
                        current = loc.IsAbsoluteUri ? loc.ToString() : new Uri(new Uri(current), loc).ToString();
                        continue;
                    }
                    if (code == 206)
                    {
                        long total = resp.Content.Headers.ContentRange?.Length ?? -1;
                        if (total <= 0) throw new InvalidDataException("服务器未返回文件大小。");
                        return new ProbeResult(current, total, true);
                    }
                    if (code == 200)
                    {
                        long total = resp.Content.Headers.ContentLength ?? -1;
                        return new ProbeResult(current, total, false);
                    }
                    throw new IOException($"服务器返回 HTTP {code}。");
                }
                throw new IOException("重定向次数过多。");
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                if (ex is OperationCanceledException) ex = new TimeoutException("连接超时");
                last = ex;
                if (attempt < MaxAttempts) await Task.Delay(500 * attempt, ct).ConfigureAwait(false);
            }
        }
        throw new IOException($"连接下载服务器失败：{last?.Message}", last);
    }

    private static async Task DownloadSegmentedAsync(HttpClient client, string url, long total, string path, DownloadStats stats, CancellationToken ct)
    {
        using (var fs = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.ReadWrite))
            fs.SetLength(total);

        var tasks = new Task[SegmentCount];
        long segmentSize = total / SegmentCount;
        for (int i = 0; i < SegmentCount; i++)
        {
            long start = segmentSize * i;
            long end = i == SegmentCount - 1 ? total - 1 : segmentSize * (i + 1) - 1;
            tasks[i] = Task.Run(() => DownloadSegmentAsync(client, url, start, end, path, stats, ct), CancellationToken.None);
        }
        await Task.WhenAll(tasks).ConfigureAwait(false);
    }

    private static async Task DownloadSegmentAsync(HttpClient client, string url, long start, long end, string path, DownloadStats stats, CancellationToken ct)
    {
        long length = end - start + 1;
        Exception? last = null;
        for (int attempt = 1; attempt <= MaxAttempts; attempt++)
        {
            ct.ThrowIfCancellationRequested();
            long written = 0;
            try
            {
                using var fs = new FileStream(path, FileMode.Open, FileAccess.Write, FileShare.ReadWrite, BufferSize, FileOptions.Asynchronous);
                fs.Seek(start, SeekOrigin.Begin);
                using var req = new HttpRequestMessage(HttpMethod.Get, url);
                req.Headers.TryAddWithoutValidation("Range", $"bytes={start}-{end}");
                using var headerTimeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
                headerTimeout.CancelAfter(HeaderTimeout);
                using var resp = await client.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, headerTimeout.Token).ConfigureAwait(false);
                if ((int)resp.StatusCode != 206) throw new IOException($"分段请求返回 HTTP {(int)resp.StatusCode}。");
                using var stream = await resp.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
                var buffer = new byte[BufferSize];
                long remaining = length;
                while (remaining > 0)
                {
                    ct.ThrowIfCancellationRequested();
                    using var readTimeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
                    readTimeout.CancelAfter(ReadTimeout);
                    int n;
                    try
                    {
                        n = await stream.ReadAsync(buffer.AsMemory(0, (int)Math.Min(BufferSize, remaining)), readTimeout.Token).ConfigureAwait(false);
                    }
                    catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                    {
                        throw new TimeoutException("读取超时");
                    }
                    if (n <= 0) throw new IOException("连接提前结束");
                    await fs.WriteAsync(buffer.AsMemory(0, n), CancellationToken.None).ConfigureAwait(false);
                    written += n;
                    remaining -= n;
                    Interlocked.Add(ref stats.Downloaded, n);
                }
                return;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                Interlocked.Add(ref stats.Downloaded, -written);
                last = ex;
                if (attempt < MaxAttempts)
                {
                    try { await Task.Delay(500 * attempt, ct).ConfigureAwait(false); }
                    catch (OperationCanceledException) { throw; }
                }
            }
        }
        throw new IOException($"下载失败（重试 {MaxAttempts} 次后）：{last?.Message}", last);
    }

    private static async Task DownloadSingleAsync(HttpClient client, string url, long total, string path, DownloadStats stats, CancellationToken ct)
    {
        Exception? last = null;
        for (int attempt = 1; attempt <= MaxAttempts; attempt++)
        {
            ct.ThrowIfCancellationRequested();
            long written = 0;
            try
            {
                using var fs = new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.Read, BufferSize, FileOptions.Asynchronous);
                using var req = new HttpRequestMessage(HttpMethod.Get, url);
                using var headerTimeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
                headerTimeout.CancelAfter(HeaderTimeout);
                using var resp = await client.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, headerTimeout.Token).ConfigureAwait(false);
                resp.EnsureSuccessStatusCode();
                using var stream = await resp.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
                var buffer = new byte[BufferSize];
                while (true)
                {
                    ct.ThrowIfCancellationRequested();
                    using var readTimeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
                    readTimeout.CancelAfter(ReadTimeout);
                    int n;
                    try
                    {
                        n = await stream.ReadAsync(buffer.AsMemory(), readTimeout.Token).ConfigureAwait(false);
                    }
                    catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                    {
                        throw new TimeoutException("读取超时");
                    }
                    if (n <= 0) break;
                    await fs.WriteAsync(buffer.AsMemory(0, n), CancellationToken.None).ConfigureAwait(false);
                    written += n;
                    Interlocked.Add(ref stats.Downloaded, n);
                }
                if (total > 0 && written != total) throw new IOException("连接提前结束");
                return;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                Interlocked.Add(ref stats.Downloaded, -written);
                last = ex;
                if (attempt < MaxAttempts)
                {
                    try { await Task.Delay(500 * attempt, ct).ConfigureAwait(false); }
                    catch (OperationCanceledException) { throw; }
                }
            }
        }
        throw new IOException($"下载失败（重试 {MaxAttempts} 次后）：{last?.Message}", last);
    }
}

internal static class DependencySetup
{
    public const string WebView2BootstrapperUrl = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
    public const string WebView2OfficialPage = "https://developer.microsoft.com/zh-cn/microsoft-edge/webview2/";
    public const string WebView2StandaloneUrl = "https://go.microsoft.com/fwlink/?LinkId=2124701";
    public const string ReleaseUrl = "https://github.com/Yklm-114514-yys/whaleshell/releases/latest";

    public static bool WebView2Available(string? browserFolder)
    {
        try
        {
            CoreWebView2Environment.GetAvailableBrowserVersionString(browserFolder);
            return true;
        }
        catch (Exception)
        {
            return false;
        }
    }

    // 自带目录或系统安装的运行时任一可用即视为就绪（自动安装装的是系统运行时）
    public static bool AnyWebView2Available(string? browserFolder) =>
        WebView2Available(browserFolder) || WebView2Available(null);

    // 缺少 WebView2 时先弹确认（说明下载与安装的内容、体积、权限），确认后才下载安装；
    // 装完仍缺或失败时给出重试与手动下载入口
    public static bool EnsureWebView2(string? browserFolder)
    {
        if (WebView2Available(browserFolder)) return true;

        // 未经确认不下载任何文件；取消即退出，调用方也不会创建 data 目录
        if (!ConfirmInstall()) return false;

        while (true)
        {
            DependencyInstallForm.Outcome outcome;
            string? error;
            bool recheckFailed;
            using (var form = new DependencyInstallForm(browserFolder))
            {
                form.ShowDialog();
                outcome = form.Result;
                error = form.Error;
                recheckFailed = form.RecheckFailed;
            }

            if (outcome == DependencyInstallForm.Outcome.Installed && AnyWebView2Available(browserFolder)) return true;
            if (outcome == DependencyInstallForm.Outcome.Cancelled) return false;

            string message = recheckFailed
                ? "安装程序已完成，但重新检测仍未发现 WebView2 运行时。\n\n点击“是”重新下载并安装；点击“否”查看手动下载地址；点击“取消”退出程序。"
                : $"自动安装 WebView2 运行时失败：\n{error}\n\n点击“是”重试；点击“否”查看手动下载地址；点击“取消”退出程序。";
            string log = WriteFailureLog(error, recheckFailed);
            var choice = NoticeDialog.Ask("WhaleShell", message + "\n\n详细原因已记录：\n" + log, MessageBoxButtons.YesNoCancel);
            if (choice == DialogResult.Yes) continue;
            if (choice == DialogResult.No)
            {
                using var manual = new ManualLinksForm();
                manual.ShowDialog();
            }
            return false;
        }
    }

    // 自动安装失败时把原因写进临时目录，便于用户反馈问题
    private static string WriteFailureLog(string? error, bool recheckFailed)
    {
        try
        {
            var dir = Path.Combine(Path.GetTempPath(), "WhaleShell");
            Directory.CreateDirectory(dir);
            var path = Path.Combine(dir, "install-error.log");
            string bundled = Program.BundledRuntimeFolder() ?? "无（自带运行时缺失或不可用）";
            string system = WebView2Available(null) ? "可用" : "不可用";
            File.AppendAllText(path,
                $"[{DateTime.Now:yyyy-MM-dd HH:mm:ss}] 自动安装失败\n" +
                $"原因：{error}\n" +
                $"重检失败：{recheckFailed}\n" +
                $"自带运行时：{bundled}\n" +
                $"系统运行时：{system}\n\n");
            return path;
        }
        catch (Exception)
        {
            return "（日志写入失败）";
        }
    }

    // 安装依赖前的二次确认：写清楚要下载什么、多大、要不要管理员权限
    private static bool ConfirmInstall()
    {
        const string message =
            "缺少运行环境：Microsoft Edge WebView2 运行时。\n\n" +
            "点击“确定”后，程序将联网从微软官方服务器下载在线安装器（约 2 MB），" +
            "并由它下载并安装 WebView2 运行时（约 150–300 MB，视系统而定）。\n" +
            "安装包会校验数字签名；安装过程需要管理员权限，可能弹出“用户账户控制”窗口。\n\n" +
            "点击“取消”将退出程序，不下载、不安装任何内容。";
        return NoticeDialog.Ask("WhaleShell — 确认下载并安装运行环境", message, MessageBoxButtons.OKCancel) == DialogResult.OK;
    }
}

internal sealed class DependencyInstallForm : Form
{
    public enum Outcome { Installed, Failed, Cancelled }

    private readonly string? browserFolder;
    private readonly CancellationTokenSource cts = new();
    private readonly DownloadStats stats = new();
    private readonly System.Windows.Forms.Timer timer = new() { Interval = 150 };
    private readonly Label titleLabel;
    private readonly Label bodyLabel;
    private readonly Label statusLabel;
    private readonly ProgressBar bar;
    private readonly Label detailLabel;
    private readonly Button cancelButton;
    private long lastBytes;
    private long lastTick = Environment.TickCount64;
    private bool installing;
    private bool completed;

    public Outcome Result { get; private set; } = Outcome.Failed;
    public string? Error { get; private set; }
    public bool RecheckFailed { get; private set; }

    public DependencyInstallForm(string? browserFolder)
    {
        this.browserFolder = browserFolder;
        Text = "WhaleShell — 安装运行环境";
        Icon = AppIcon.Load();
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(600, 300);
        Font = new Font("Microsoft YaHei UI", 9F);
        BackColor = SystemColors.Control;
        ForeColor = SystemColors.ControlText;
        DoubleBuffered = true;

        titleLabel = new Label
        {
            Text = "缺少运行环境：Microsoft Edge WebView2 运行时",
            Font = new Font("Microsoft YaHei UI", 12F, FontStyle.Bold),
            AutoSize = true,
            Location = new Point(24, 20)
        };
        bodyLabel = new Label
        {
            Text = "程序依靠该运行时显示网页。将自动下载微软官方在线安装器（约 2 MB），并由它下载并安装 WebView2 运行时（约 150–300 MB，取决于系统）。全程需要联网，安装时需要管理员权限。",
            AutoSize = false,
            Location = new Point(24, 58),
            Size = new Size(552, 44)
        };
        statusLabel = new Label
        {
            Text = "",
            AutoSize = false,
            Location = new Point(24, 112),
            Size = new Size(552, 42)
        };
        bar = new ProgressBar
        {
            Minimum = 0,
            Maximum = 1000,
            Style = ProgressBarStyle.Marquee,
            Location = new Point(24, 164),
            Size = new Size(552, 20)
        };
        detailLabel = new Label
        {
            Text = "",
            AutoSize = false,
            Location = new Point(24, 190),
            Size = new Size(552, 20)
        };
        cancelButton = new Button
        {
            Text = "取消",
            Location = new Point(480, 242),
            Size = new Size(96, 34)
        };
        cancelButton.Click += OnCancelClicked;

        Controls.AddRange(new Control[] { titleLabel, bodyLabel, statusLabel, bar, detailLabel, cancelButton });
        AcceptButton = cancelButton;
        CancelButton = cancelButton;
        timer.Tick += OnTick;
        Shown += async (_, _) =>
        {
            Refresh();
            Update();
            await RunAsync();
        };
        FormClosing += OnFormClosing;
    }

    private void OnFormClosing(object? sender, FormClosingEventArgs e)
    {
        if (completed) return;
        e.Cancel = true;
        if (!installing) cts.Cancel();
    }

    private void OnCancelClicked(object? sender, EventArgs e)
    {
        if (installing) return;
        cancelButton.Enabled = false;
        statusLabel.Text = "正在取消…";
        cts.Cancel();
    }

    private void SetStatus(string text, bool marquee)
    {
        if (IsDisposed) return;
        void Apply()
        {
            if (IsDisposed) return;
            statusLabel.Text = text;
            if (marquee)
            {
                if (bar.Style != ProgressBarStyle.Marquee) bar.Style = ProgressBarStyle.Marquee;
                detailLabel.Text = "";
            }
            else if (bar.Style != ProgressBarStyle.Blocks)
            {
                bar.Style = ProgressBarStyle.Blocks;
                bar.Value = 0;
                lastBytes = 0;
                lastTick = Environment.TickCount64;
            }
        }
        if (InvokeRequired) BeginInvoke(Apply); else Apply();
    }

    private void OnTick(object? sender, EventArgs e)
    {
        if (bar.Style == ProgressBarStyle.Marquee) return;
        long total = Interlocked.Read(ref stats.Total);
        long downloaded = Interlocked.Read(ref stats.Downloaded);
        if (total <= 0) return;
        bar.Value = (int)Math.Clamp(downloaded * 1000 / total, 0, 1000);
        long now = Environment.TickCount64;
        double dt = (now - lastTick) / 1000.0;
        if (dt < 0.15) return;
        double speed = Math.Max(0, (downloaded - lastBytes) / dt / (1024 * 1024));
        lastBytes = downloaded;
        lastTick = now;
        detailLabel.Text = $"{downloaded / 1048576.0:0.0} MB / {total / 1048576.0:0.0} MB    {speed:0.0} MB/s";
    }

    private async Task RunAsync()
    {
        string? downloaded = null;
        try
        {
            timer.Start();
            SetStatus("正在连接微软服务器，获取 WebView2 在线安装器（约 2 MB）…", true);
            downloaded = await Downloader.DownloadAsync(DependencySetup.WebView2BootstrapperUrl, 1_000_000, stats, cts.Token);
            SetStatus("正在校验安装包（数字签名）…", true);
            await Task.Run(() => Downloader.Verify(downloaded, null, 1_000_000, true), cts.Token);

            installing = true;
            if (!IsDisposed) BeginInvoke(new Action(() =>
            {
                cancelButton.Enabled = false;
                SetStatus("正在安装 Microsoft Edge WebView2 运行时…\n微软安装器正在下载并安装运行时，可能需要几分钟；如弹出“用户账户控制”，请点击“是”。", true);
            }));

            int code = await LaunchInstallerAsync(downloaded, "/silent /install");
            if (code != 0 && code != 3010)
            {
                Error = code == 1602 ? "安装已被取消。" : $"安装程序返回错误代码 {code}。";
                Result = Outcome.Failed;
                return;
            }
            SetStatus("正在确认安装结果…", true);
            // 微软安装器返回后系统注册表可能还没更新，多等一会儿再判定
            for (int i = 0; i < 30; i++)
            {
                if (DependencySetup.AnyWebView2Available(browserFolder))
                {
                    Result = Outcome.Installed;
                    return;
                }
                await Task.Delay(1000);
            }
            RecheckFailed = true;
            Error = "安装程序已完成，但重新检测仍未发现 WebView2 运行时。";
            Result = Outcome.Failed;
        }
        catch (OperationCanceledException)
        {
            Result = Outcome.Cancelled;
        }
        catch (Exception ex)
        {
            Error = ex.Message;
            Result = Outcome.Failed;
        }
        finally
        {
            if (downloaded != null) Downloader.Cleanup(downloaded);
            timer.Stop();
            completed = true;
            if (!IsDisposed) Close();
        }
    }

    private static async Task<int> LaunchInstallerAsync(string exePath, string args)
    {
        return await Task.Run(() =>
        {
            Process? process;
            try
            {
                process = Process.Start(new ProcessStartInfo(exePath, args)
                {
                    UseShellExecute = true,
                    Verb = "runas",
                    WorkingDirectory = Path.GetDirectoryName(exePath)
                });
            }
            catch (Win32Exception ex) when (ex.NativeErrorCode == 1223)
            {
                throw new InvalidOperationException("未授予管理员权限，自动安装已取消。");
            }
            catch (Win32Exception ex)
            {
                throw new InvalidOperationException($"无法启动安装程序：{ex.Message}");
            }
            if (process == null) throw new InvalidOperationException("无法启动安装程序。");
            using (process)
            {
                if (!process.WaitForExit(20 * 60 * 1000))
                    throw new TimeoutException("安装程序超过 20 分钟仍未结束，请稍后重新打开本程序重试。");
                return process.ExitCode;
            }
        });
    }
}

internal sealed class ManualLinksForm : Form
{
    public ManualLinksForm()
    {
        Text = "手动下载运行环境";
        Icon = AppIcon.Load();
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(620, 300);
        Font = new Font("Microsoft YaHei UI", 9F);
        BackColor = SystemColors.Control;
        ForeColor = SystemColors.ControlText;
        DoubleBuffered = true;

        var title = new Label
        {
            Text = "手动下载并安装 WebView2 运行时",
            Font = new Font("Microsoft YaHei UI", 12F, FontStyle.Bold),
            AutoSize = true,
            Location = new Point(24, 20)
        };
        var tip = new Label
        {
            Text = "自动安装未完成。可点击下方链接手动下载安装，装好后重新打开 WhaleShell。",
            AutoSize = true,
            Location = new Point(24, 58)
        };
        var official = new LinkLabel
        {
            Text = "① 打开微软 WebView2 官方下载页（推荐）",
            AutoSize = true,
            Location = new Point(40, 100)
        };
        official.LinkClicked += (_, _) => Open(DependencySetup.WebView2OfficialPage);
        var standalone = new LinkLabel
        {
            Text = "② 直接下载 WebView2 独立安装包（x64，约 295 MB）",
            AutoSize = true,
            Location = new Point(40, 136)
        };
        standalone.LinkClicked += (_, _) => Open(DependencySetup.WebView2StandaloneUrl);
        var release = new LinkLabel
        {
            Text = "③ 下载自带运行时的 WhaleShell 版本（免安装）",
            AutoSize = true,
            Location = new Point(40, 172)
        };
        release.LinkClicked += (_, _) => Open(DependencySetup.ReleaseUrl);
        var hint = new Label
        {
            Text = "下载安装完成后重新打开 WhaleShell 即可。",
            ForeColor = SystemColors.GrayText,
            AutoSize = true,
            Location = new Point(40, 212)
        };
        var close = new Button
        {
            Text = "关闭",
            Size = new Size(110, 34),
            Location = new Point(ClientSize.Width - 134, ClientSize.Height - 54)
        };
        close.Click += (_, _) => Close();

        Controls.AddRange(new Control[] { title, tip, official, standalone, release, hint, close });
        AcceptButton = close;
        CancelButton = close;

        // 显示时立即完整重绘
        Shown += (_, _) =>
        {
            Refresh();
            Update();
        };
    }

    private static void Open(string url)
    {
        try { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); }
        catch (Exception) { }
    }
}
