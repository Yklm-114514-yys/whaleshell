using System.Reflection;
using Microsoft.Win32;

namespace WhaleShell;

// 四版本统一：安装后全部落在 %LOCALAPPDATA%\WhaleShell（本体 + 依赖），这里登记「已安装的应用」卸载项并释放卸载器
internal static class InstallRegistration
{
    private const string UninstallKeyPath = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\WhaleShell";

    public static void Ensure()
    {
        try
        {
            string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string root = Path.GetFullPath(Path.Combine(local, "WhaleShell"));
            Directory.CreateDirectory(root);

            string uninstaller = Path.Combine(root, "uninstall.exe");
            WriteUninstaller(uninstaller);
            if (!File.Exists(uninstaller)) return;

            string uninstallString = "\"" + uninstaller + "\" --mode=install";

            var ver = typeof(InstallRegistration).Assembly.GetName().Version ?? new Version(1, 1, 0);
            string version = ver.Major + "." + ver.Minor + "." + ver.Build;

            using var key = Registry.CurrentUser.CreateSubKey(UninstallKeyPath);
            if (key == null) return;
            object? previousVersion = key.GetValue("DisplayVersion");
            bool newVersion = previousVersion == null || (string)previousVersion != version;

            key.SetValue("DisplayName", "WhaleShell", RegistryValueKind.String);
            key.SetValue("DisplayVersion", version, RegistryValueKind.String);
            key.SetValue("Publisher", "WhaleShell", RegistryValueKind.String);
            key.SetValue("DisplayIcon", "\"" + uninstaller + "\",0", RegistryValueKind.String);
            key.SetValue("InstallLocation", root, RegistryValueKind.String);
            key.SetValue("UninstallString", uninstallString, RegistryValueKind.String);
            key.SetValue("NoModify", 1, RegistryValueKind.DWord);
            key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
            key.SetValue("Comments", "WhaleShell — 第三方网页窗口容器（DeepSeek 网页版）", RegistryValueKind.String);
            key.SetValue("URLInfoAbout", "https://github.com/Yklm-114514-yys/whaleshell", RegistryValueKind.String);
            if (newVersion)
            {
                key.SetValue("InstallDate", DateTime.Now.ToString("yyyyMMdd"), RegistryValueKind.String);
            }
            if (newVersion || key.GetValue("EstimatedSize") == null)
            {
                long size = 0;
                try { size = DirSize(root); } catch (Exception) { }
                if (size > 0) key.SetValue("EstimatedSize", (int)Math.Min(int.MaxValue, size / 1024), RegistryValueKind.DWord);
            }
        }
        catch (Exception)
        {
        }
    }

    private static void WriteUninstaller(string target)
    {
        using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("uninstaller.exe");
        if (stream == null) return; // 手工构建（未传 UninstallerExe）时没有嵌入资源
        using var ms = new MemoryStream();
        stream.CopyTo(ms);
        var data = ms.ToArray();
        try
        {
            if (File.Exists(target) && new FileInfo(target).Length == data.Length) return;
        }
        catch (Exception)
        {
        }
        try
        {
            string tmp = target + ".tmp";
            File.WriteAllBytes(tmp, data);
            File.Move(tmp, target, true);
        }
        catch (Exception)
        {
            try
            {
                File.Delete(target);
                File.WriteAllBytes(target, data);
            }
            catch (Exception)
            {
            }
        }
    }

    private static long DirSize(string dir)
    {
        long total = 0;
        foreach (var f in Directory.EnumerateFiles(dir, "*", SearchOption.AllDirectories))
        {
            try { total += new FileInfo(f).Length; } catch (Exception) { }
        }
        return total;
    }
}
