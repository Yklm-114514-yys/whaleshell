namespace WhaleShell;

internal static class AppInfo
{
    public static Version Version => typeof(AppInfo).Assembly.GetName().Version ?? new Version(0, 0, 0);
    public static string ShortVersion => $"{Version.Major}.{Version.Minor}.{Version.Build}";
    public static string UserAgent => "WhaleShell/" + ShortVersion;
}
