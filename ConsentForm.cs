using System.Reflection;
using System.Text;

namespace WhaleShell;

// 首次启动的《免责声明与法律条款》：托管端与自解压安装器共用同一份代码与 terms.txt
internal sealed class ConsentForm : Form
{
    // 条款正文来自 terms.txt（原生引导、托管端、自解压安装器共用），避免几份法律文本不一致
    private static string LoadTerms()
    {
        var asm = Assembly.GetExecutingAssembly();
        var name = asm.GetManifestResourceNames().FirstOrDefault(n => n.EndsWith("terms.txt", StringComparison.OrdinalIgnoreCase));
        var stream = name != null ? asm.GetManifestResourceStream(name) : null;
        if (stream == null) throw new InvalidOperationException("缺少条款文本资源。");
        using (stream)
        using (var reader = new StreamReader(stream, Encoding.UTF8))
            return reader.ReadToEnd();
    }

    public ConsentForm(Icon? icon)
    {
        Text = "免责声明与法律条款";
        Icon = icon;
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        ShowInTaskbar = false;
        StartPosition = FormStartPosition.CenterScreen;
        ClientSize = new Size(1000, 780);
        Font = new Font("Microsoft YaHei UI", 9F);
        BackColor = SystemColors.Control;
        ForeColor = SystemColors.ControlText;
        DoubleBuffered = true;

        var body = new RichTextBox
        {
            Text = LoadTerms(),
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
        var allow = new Button { Text = "同意", Size = new Size(110, 34), DialogResult = DialogResult.Yes };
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

        // 显示时立即完整重绘
        Shown += (_, _) =>
        {
            Refresh();
            Update();
        };
    }

    // 代码创建的窗体不做 DPI 缩放，按当前 DPI 放大整棵控件树；字体保持磅值，随 DPI 自然变大
    protected override void OnLoad(EventArgs e)
    {
        base.OnLoad(e);

        float factor = DeviceDpi / 96f;
        if (factor > 1.01f) Scale(new SizeF(factor, factor));

        // 小屏上收敛到工作区，避免按钮跑到屏幕外
        var work = Screen.FromControl(this).WorkingArea;
        var frame = new Size(Width - ClientSize.Width, Height - ClientSize.Height);
        ClientSize = new Size(
            Math.Min(ClientSize.Width, work.Width - frame.Width - 40),
            Math.Min(ClientSize.Height, work.Height - frame.Height - 40));
        CenterToScreen();
    }
}
