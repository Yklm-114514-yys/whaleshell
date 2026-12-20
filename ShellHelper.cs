using System.Diagnostics;
using System.Reflection;

namespace WhaleShell;

// 快捷方式与「用完删除自身」的小工具：托管端与自解压引导共用
internal static class ShellHelper
{
    // 在桌面创建（或覆盖）WhaleShell.lnk，指向安装目录里的本体
    public static void CreateDesktopShortcut(string targetExe)
    {
        try
        {
            string desktop = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
            if (string.IsNullOrEmpty(desktop)) return;
            string lnk = Path.Combine(desktop, "WhaleShell.lnk");
            var type = Type.GetTypeFromProgID("WScript.Shell");
            if (type == null) return;
            object shell = Activator.CreateInstance(type)!;
            object shortcut = type.InvokeMember("CreateShortcut", BindingFlags.InvokeMethod, null, shell, new object[] { lnk })!;
            var st = shortcut.GetType();
            st.InvokeMember("TargetPath", BindingFlags.SetProperty, null, shortcut, new object[] { targetExe });
            st.InvokeMember("WorkingDirectory", BindingFlags.SetProperty, null, shortcut, new object[] { Path.GetDirectoryName(targetExe) ?? "" });
            st.InvokeMember("IconLocation", BindingFlags.SetProperty, null, shortcut, new object[] { targetExe + ",0" });
            st.InvokeMember("Description", BindingFlags.SetProperty, null, shortcut, new object[] { "WhaleShell" });
            st.InvokeMember("Save", BindingFlags.InvokeMethod, null, shortcut, null);
        }
        catch (Exception)
        {
        }
    }

    // 进程退出后由隐藏 cmd 删除文件（用于安装完成后清掉安装包 exe 自身）
    public static void DeleteFileLater(string path)
    {
        try
        {
            if (string.IsNullOrEmpty(path)) return;
            var psi = new ProcessStartInfo("cmd.exe",
                "/c for /l %i in (1,1,60) do @(ping -n 2 127.0.0.1 >nul & del /f /q \"" + path + "\" >nul 2>nul & if not exist \"" + path + "\" exit)")
            {
                CreateNoWindow = true,
                UseShellExecute = false,
                WindowStyle = ProcessWindowStyle.Hidden,
                WorkingDirectory = Path.GetTempPath()
            };
            Process.Start(psi);
        }
        catch (Exception)
        {
        }
    }
}
