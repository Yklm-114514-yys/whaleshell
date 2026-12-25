using WhaleShell;

namespace WhaleShell.Tests;

public sealed class ConsentMarkerTests
{
    private const string EmptyBytesHash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    private const string CurrentHash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    private static readonly DateTime AcceptedAt = new(2026, 1, 2, 3, 4, 5);

    [Fact]
    public void ComputeTermsHash_EmptyBytes_ReturnsKnownSha256()
    {
        Assert.Equal(EmptyBytesHash, ConsentMarker.ComputeTermsHash([]));
    }

    [Fact]
    public void ComputeTermsHash_ReturnsLowercaseSha256Hex()
    {
        string hash = ConsentMarker.ComputeTermsHash("WhaleShell"u8.ToArray());

        Assert.Matches("^[0-9a-f]{64}$", hash);
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData(" \t\r\n")]
    public void Evaluate_MissingContent_ReturnsMissing(string? content)
    {
        Assert.Equal(ConsentMarkerState.Missing, ConsentMarker.Evaluate(content, CurrentHash));
    }

    [Fact]
    public void Evaluate_LegacyTimestamp_ReturnsLegacyAccepted()
    {
        Assert.Equal(ConsentMarkerState.LegacyAccepted,
            ConsentMarker.Evaluate("2026-01-02 03:04:05", CurrentHash));
    }

    [Fact]
    public void Evaluate_MatchingHash_ReturnsAccepted()
    {
        string marker = ConsentMarker.Format(AcceptedAt, CurrentHash);

        Assert.Equal(ConsentMarkerState.Accepted, ConsentMarker.Evaluate(marker, CurrentHash));
    }

    [Fact]
    public void Evaluate_HashCaseDifference_ReturnsAccepted()
    {
        string marker = ConsentMarker.Format(AcceptedAt, CurrentHash.ToUpperInvariant());

        Assert.Equal(ConsentMarkerState.Accepted, ConsentMarker.Evaluate(marker, CurrentHash));
    }

    [Fact]
    public void Evaluate_DifferentHash_ReturnsOutdated()
    {
        string marker = ConsentMarker.Format(AcceptedAt, new string('a', 64));

        Assert.Equal(ConsentMarkerState.Outdated, ConsentMarker.Evaluate(marker, CurrentHash));
    }

    [Fact]
    public void Evaluate_CrlfMarker_ReturnsAccepted()
    {
        string marker = ConsentMarker.Format(AcceptedAt, CurrentHash).Replace("\n", "\r\n");

        Assert.Equal(ConsentMarkerState.Accepted, ConsentMarker.Evaluate(marker, CurrentHash));
    }

    [Fact]
    public void Evaluate_MarkerWithAdditionalLines_ReturnsAccepted()
    {
        string marker = "source=previous\n" + ConsentMarker.Format(AcceptedAt, CurrentHash) + "comment=extra";

        Assert.Equal(ConsentMarkerState.Accepted, ConsentMarker.Evaluate(marker, CurrentHash));
    }

    [Fact]
    public void ExtractAcceptedAt_ValidFirstLine_ReturnsTimestamp()
    {
        string marker = ConsentMarker.Format(AcceptedAt, CurrentHash);

        Assert.Equal(AcceptedAt, ConsentMarker.ExtractAcceptedAt(marker, DateTime.MaxValue));
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("not-a-timestamp\nterms_sha256=0123")]
    public void ExtractAcceptedAt_InvalidFirstLine_ReturnsFallback(string? content)
    {
        DateTime fallback = new(2025, 6, 7, 8, 9, 10);

        Assert.Equal(fallback, ConsentMarker.ExtractAcceptedAt(content, fallback));
    }
}