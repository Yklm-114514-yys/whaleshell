namespace WhaleShell;

internal static class NavigationPolicy
{
    public static bool IsInternalHost(Uri uri) =>
        uri.Host.Equals("deepseek.com", StringComparison.OrdinalIgnoreCase) ||
        uri.Host.EndsWith(".deepseek.com", StringComparison.OrdinalIgnoreCase);

    private static readonly string[] AuthHosts =
    {
        "appleid.apple.com", "idmsa.apple.com",
        "accounts.google.com",
        "login.microsoftonline.com", "login.live.com",
        "github.com",
        "open.weixin.qq.com", "open.weibo.com", "graph.qq.com"
    };

    public static bool IsAuthHost(Uri uri)
    {
        foreach (var host in AuthHosts)
        {
            if (uri.Host.Equals(host, StringComparison.OrdinalIgnoreCase) ||
                uri.Host.EndsWith("." + host, StringComparison.OrdinalIgnoreCase))
                return true;
        }
        return false;
    }
}
