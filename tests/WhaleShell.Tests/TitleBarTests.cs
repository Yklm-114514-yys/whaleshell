using System.Runtime.ExceptionServices;
using System.Runtime.InteropServices;
using WhaleShell;

namespace WhaleShell.Tests;

public sealed class TitleBarTests
{
    private const uint PW_RENDERFULLCONTENT = 2;

    [StructLayout(LayoutKind.Sequential)]
    private struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")]
    private static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);

    [Fact]
    public void TitleBarColor_IsPureWhiteAndTextIsBlack()
    {
        Assert.Equal(0x00FFFFFF, MainForm.TitleBarColor);
        Assert.Equal(0x000000, MainForm.TitleBarTextColor);
    }

    [Windows11Fact]
    public void ApplyTitleBarColor_ActiveOrInactive_CaptionStaysPureWhite()
    {
        var samples = RunSta(() =>
        {
            // 置顶保证窗口不被遮挡：PrintWindow 对被遮挡的窗口会读到遮挡物的内容；放在屏幕右下角少挡正在使用的东西
            var area = Screen.PrimaryScreen!.WorkingArea;
            using var form = new Form { Text = "WhaleShell", Width = 520, Height = 160, StartPosition = FormStartPosition.Manual, Location = new Point(area.Right - 540, area.Bottom - 180), TopMost = true };
            using var other = new Form { Text = "focus", Width = 300, Height = 120, StartPosition = FormStartPosition.Manual, Location = new Point(area.Right - 860, area.Bottom - 180) };
            MainForm.ApplyTitleBarColor(form.Handle);
            other.Show();
            form.Show();
            form.Activate();
            Pump();
            var active = SampleCaption(form);
            other.Activate();
            Pump();
            return active.Concat(SampleCaption(form));
        });

        Assert.All(samples, c => Assert.Equal(Color.White.ToArgb(), c.ToArgb()));
    }

    // DWM 不支持读回标题栏颜色，只能把窗口渲染成位图后采样标题栏中部（避开左侧标题和右侧按钮）
    private static Color[] SampleCaption(Form form)
    {
        GetWindowRect(form.Handle, out RECT rect);
        using var bitmap = new Bitmap(rect.Right - rect.Left, rect.Bottom - rect.Top);
        using (var g = Graphics.FromImage(bitmap))
        {
            IntPtr hdc = g.GetHdc();
            try { PrintWindow(form.Handle, hdc, PW_RENDERFULLCONTENT); }
            finally { g.ReleaseHdc(hdc); }
        }
        return new[] { 0.3, 0.4, 0.5 }.Select(x => bitmap.GetPixel((int)(bitmap.Width * x), 15)).ToArray();
    }

    private static void Pump()
    {
        for (int i = 0; i < 20; i++) { Application.DoEvents(); Thread.Sleep(50); }
    }

    private static T RunSta<T>(Func<T> action)
    {
        Exception? error = null;
        T result = default!;
        var thread = new Thread(() =>
        {
            try { result = action(); }
            catch (Exception ex) { error = ex; }
        }) { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        if (error != null) ExceptionDispatchInfo.Capture(error).Throw();
        return result;
    }
}

// DWMWA_CAPTION_COLOR 自 Windows 11（build 22000）起支持，CI 若是 Windows Server 2022 则跳过
internal sealed class Windows11FactAttribute : FactAttribute
{
    public Windows11FactAttribute()
    {
        if (Environment.OSVersion.Version.Build < 22000) Skip = "DWMWA_CAPTION_COLOR 需要 Windows 11";
    }
}
