namespace WhaleShell;

// 自绘模态提示框（替代系统 MessageBox）：实心背景、显示时立即完整绘制，
// 避免系统对话框在部分环境下只剩标题栏空白、要悬停才重绘。托管端与自解压安装器共用。
internal sealed class NoticeDialog : Form
{
    private NoticeDialog(string title, string text, IReadOnlyList<(string Label, DialogResult Result)> specs)
    {
        Text = title;
        Icon = Icon.ExtractAssociatedIcon(Environment.ProcessPath!);
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        ShowInTaskbar = true;
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = SystemColors.Control;
        ForeColor = SystemColors.ControlText;
        Font = new Font("Microsoft YaHei UI", 9F);
        DoubleBuffered = true;
        AutoSize = true;
        AutoSizeMode = AutoSizeMode.GrowAndShrink;
        Padding = new Padding(20, 20, 20, 16);

        var work = Screen.FromPoint(Cursor.Position).WorkingArea;
        int bodyMaxWidth = Math.Min(620, Math.Max(220, (int)(work.Width * 0.9) - 96));

        var body = new Label
        {
            Text = text,
            AutoSize = true,
            MaximumSize = new Size(bodyMaxWidth, 0),
            UseMnemonic = false,
            Margin = new Padding(0, 0, 0, 16),
            BackColor = SystemColors.Control,
            ForeColor = SystemColors.ControlText
        };

        // FlowDirection.RightToLeft：先加的按钮排在最右，所以从右往左添加
        var buttonRow = new FlowLayoutPanel
        {
            AutoSize = true,
            AutoSizeMode = AutoSizeMode.GrowAndShrink,
            FlowDirection = FlowDirection.RightToLeft,
            WrapContents = false,
            Anchor = AnchorStyles.Right,
            Margin = new Padding(0),
            BackColor = SystemColors.Control
        };
        Button? first = null;
        Button? cancel = null;
        for (int i = specs.Count - 1; i >= 0; i--)
        {
            var btn = new Button
            {
                Text = specs[i].Label,
                DialogResult = specs[i].Result,
                Size = new Size(96, 32),
                Margin = new Padding(8, 0, 0, 0),
                BackColor = SystemColors.Control,
                ForeColor = SystemColors.ControlText,
                UseVisualStyleBackColor = true
            };
            if (specs[i].Result == DialogResult.Cancel) cancel = btn;
            buttonRow.Controls.Add(btn);
            if (i == 0) first = btn;
        }

        var layout = new TableLayoutPanel
        {
            ColumnCount = 1,
            RowCount = 2,
            AutoSize = true,
            AutoSizeMode = AutoSizeMode.GrowAndShrink,
            Dock = DockStyle.Fill,
            BackColor = SystemColors.Control,
            Margin = new Padding(0)
        };
        layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        layout.Controls.Add(body, 0, 0);
        layout.Controls.Add(buttonRow, 0, 1);
        Controls.Add(layout);

        AcceptButton = first;
        CancelButton = cancel ?? first;

        // 显示时立即完整重绘一次
        Shown += (_, _) =>
        {
            Refresh();
            Update();
        };
    }

    private static List<(string Label, DialogResult Result)> Specs(MessageBoxButtons kind)
    {
        var specs = new List<(string, DialogResult)>();
        if (kind == MessageBoxButtons.OK)
        {
            specs.Add(("确定", DialogResult.OK));
        }
        else if (kind == MessageBoxButtons.OKCancel)
        {
            specs.Add(("确定", DialogResult.OK));
            specs.Add(("取消", DialogResult.Cancel));
        }
        else
        {
            specs.Add(("是", DialogResult.Yes));
            specs.Add(("否", DialogResult.No));
            specs.Add(("取消", DialogResult.Cancel));
        }
        return specs;
    }

    public static DialogResult Ask(string title, string text, MessageBoxButtons kind) =>
        AskCustom(title, text, Specs(kind).ToArray());

    public static DialogResult AskCustom(string title, string text, params (string Label, DialogResult Result)[] buttons)
    {
        using var dialog = new NoticeDialog(title, text, buttons);
        return dialog.ShowDialog();
    }
}
