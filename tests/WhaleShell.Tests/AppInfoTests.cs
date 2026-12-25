using WhaleShell;

namespace WhaleShell.Tests;

public sealed class AppInfoTests
{
    [Fact]
    public void ShortVersion_MatchesAssemblyVersion()
    {
        string expected = $"{AppInfo.Version.Major}.{AppInfo.Version.Minor}.{AppInfo.Version.Build}";

        Assert.Equal(expected, AppInfo.ShortVersion);
    }

    [Fact]
    public void UserAgent_ContainsShortVersion()
    {
        Assert.Equal("WhaleShell/" + AppInfo.ShortVersion, AppInfo.UserAgent);
    }

    [Fact]
    public void Version_IsRelease111()
    {
        Assert.NotEqual(new Version(0, 0, 0), AppInfo.Version);
        Assert.Equal("1.1.1", AppInfo.ShortVersion);
    }

    [Fact]
    public void CurrentTermsHash_FindsEmbeddedTerms()
    {
        Assert.Matches("^[0-9a-f]{64}$", AppPaths.CurrentTermsHash());
    }
}