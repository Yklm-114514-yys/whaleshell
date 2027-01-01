using WhaleShell;

namespace WhaleShell.Tests;

public sealed class NavigationPolicyTests
{
    [Theory]
    [InlineData("https://deepseek.com/")]
    [InlineData("https://chat.deepseek.com/")]
    [InlineData("https://a.b.deepseek.com/x")]
    public void IsInternalHost_AllowedHost_ReturnsTrue(string address)
    {
        Assert.True(NavigationPolicy.IsInternalHost(new Uri(address)));
    }

    [Theory]
    [InlineData("https://evil-deepseek.com/")]
    [InlineData("https://deepseek.com.evil.com/")]
    [InlineData("https://example.com/")]
    public void IsInternalHost_OtherHost_ReturnsFalse(string address)
    {
        Assert.False(NavigationPolicy.IsInternalHost(new Uri(address)));
    }

    [Theory]
    [InlineData("https://accounts.google.com/")]
    [InlineData("https://appleid.apple.com/")]
    [InlineData("https://github.com/login")]
    [InlineData("https://login.microsoftonline.com/x")]
    [InlineData("https://open.weixin.qq.com/")]
    public void IsAuthHost_AllowedHost_ReturnsTrue(string address)
    {
        Assert.True(NavigationPolicy.IsAuthHost(new Uri(address)));
    }

    [Theory]
    [InlineData("https://google.com/")]
    [InlineData("https://evilgithub.com/")]
    [InlineData("https://example.com/")]
    public void IsAuthHost_OtherHost_ReturnsFalse(string address)
    {
        Assert.False(NavigationPolicy.IsAuthHost(new Uri(address)));
    }
}