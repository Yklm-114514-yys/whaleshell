using System.Security.Cryptography;
using System.Text;

namespace WhaleShell;

internal enum ConsentMarkerState { Missing, LegacyAccepted, Accepted, Outdated }

internal static class ConsentMarker
{
    public const string FileName = "agreement_accepted";
    public const string HashKey = "terms_sha256=";

    public static string ComputeTermsHash(byte[] termsBytes) => Convert.ToHexString(SHA256.HashData(termsBytes)).ToLowerInvariant();

    // 第一行 yyyy-MM-dd HH:mm:ss，第二行 terms_sha256=<hash>，以 \n 结尾
    public static string Format(DateTime acceptedAtLocal, string termsHash) =>
        $"{acceptedAtLocal:yyyy-MM-dd HH:mm:ss}\n{HashKey}{termsHash}\n";

    // 纯文本判断：null/空白 -> Missing；有 HashKey 行且值等于 currentTermsHash（忽略大小写）-> Accepted；
    // 有 HashKey 行但不相等 -> Outdated；没有任何 HashKey 行但非空 -> LegacyAccepted（旧版仅时间戳，迁移用）
    public static ConsentMarkerState Evaluate(string? content, string currentTermsHash)
    {
        if (string.IsNullOrWhiteSpace(content)) return ConsentMarkerState.Missing;

        bool hasHash = false;
        foreach (var rawLine in content.Split('\n'))
        {
            string line = rawLine.TrimEnd('\r');
            if (!line.StartsWith(HashKey, StringComparison.OrdinalIgnoreCase)) continue;
            hasHash = true;
            string value = line.Substring(HashKey.Length).Trim();
            if (value.Equals(currentTermsHash, StringComparison.OrdinalIgnoreCase)) return ConsentMarkerState.Accepted;
        }
        return hasHash ? ConsentMarkerState.Outdated : ConsentMarkerState.LegacyAccepted;
    }

    // 旧标记第一行若是可解析时间则返回该时间，否则返回 fallback
    public static DateTime ExtractAcceptedAt(string? content, DateTime fallback)
    {
        if (string.IsNullOrWhiteSpace(content)) return fallback;
        string firstLine = content.Split('\n')[0].TrimEnd('\r');
        return DateTime.TryParseExact(firstLine, "yyyy-MM-dd HH:mm:ss", null,
            System.Globalization.DateTimeStyles.None, out var acceptedAt) ? acceptedAt : fallback;
    }
}
