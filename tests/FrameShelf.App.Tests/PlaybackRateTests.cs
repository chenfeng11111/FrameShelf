using FrameShelf.App.Models;

namespace FrameShelf.App.Tests;

public sealed class PlaybackRateTests
{
    [Fact]
    public void TheOfferedSpeedsRunFromHalfToDoubleSpeed()
    {
        Assert.Equal([0.5, 0.75, 1.0, 1.25, 1.5, 2.0], PlaybackRates.Supported);
        Assert.Equal(1.0, PlaybackRates.Normal);
        Assert.Contains(PlaybackRates.Normal, PlaybackRates.Supported);
    }

    [Theory]
    [InlineData(0.5, 0.5)]
    [InlineData(0.75, 0.75)]
    [InlineData(1.0, 1.0)]
    [InlineData(1.25, 1.25)]
    [InlineData(1.9, 2.0)]
    [InlineData(1.7, 1.5)]
    [InlineData(1.1, 1.0)]
    [InlineData(0.4, 0.5)]
    [InlineData(9, 2.0)]
    [InlineData(0, 1.0)]
    [InlineData(-1.5, 1.0)]
    [InlineData(double.NaN, 1.0)]
    [InlineData(double.PositiveInfinity, 1.0)]
    public void StoredSpeedsSnapToTheNearestOfferedOne(double rate, double expected) =>
        Assert.Equal(expected, PlaybackRates.Normalize(rate));

    [Theory]
    [InlineData(0.5, "0.5×")]
    [InlineData(0.75, "0.75×")]
    [InlineData(1, "1×")]
    [InlineData(1.25, "1.25×")]
    [InlineData(1.5, "1.5×")]
    [InlineData(2, "2×")]
    public void LabelsUseADotAndTheMultiplicationSign(double rate, string expected) =>
        Assert.Equal(expected, PlaybackRates.Format(rate));
}