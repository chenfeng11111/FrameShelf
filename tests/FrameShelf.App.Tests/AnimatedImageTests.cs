using FrameShelf.App.Helpers;

namespace FrameShelf.App.Tests;

public sealed class AnimatedImageTests
{
    private static readonly TimeSpan[] Durations =
    [
        TimeSpan.FromMilliseconds(100),
        TimeSpan.FromMilliseconds(200),
        TimeSpan.FromMilliseconds(300)
    ];

    [Theory]
    [InlineData(0, 0)]
    [InlineData(99, 0)]
    [InlineData(100, 1)]
    [InlineData(299, 1)]
    [InlineData(300, 2)]
    [InlineData(599, 2)]
    [InlineData(600, 0)]
    [InlineData(1250, 0)]
    public void InfiniteAnimationsWrapAround(int elapsedMilliseconds, int expectedFrame) =>
        Assert.Equal(
            expectedFrame,
            AnimatedImage.GetFrameIndex(
                Durations,
                AnimatedImage.InfinitePlayCount,
                TimeSpan.FromMilliseconds(elapsedMilliseconds)));

    [Theory]
    [InlineData(0, 0)]
    [InlineData(1199, 2)]
    [InlineData(1200, -1)]
    [InlineData(5000, -1)]
    public void FiniteAnimationsEndAfterTheirPasses(int elapsedMilliseconds, int expectedFrame) =>
        Assert.Equal(
            expectedFrame,
            AnimatedImage.GetFrameIndex(Durations, 2, TimeSpan.FromMilliseconds(elapsedMilliseconds)));

    [Fact]
    public void AnAnimationWithoutPassesStillShowsItsFirstFrame() =>
        Assert.Equal(0, AnimatedImage.GetFrameIndex(Durations, 0, TimeSpan.Zero));

    [Fact]
    public void ANegativeTimeCountsAsTheStart() =>
        Assert.Equal(0, AnimatedImage.GetFrameIndex(Durations, AnimatedImage.InfinitePlayCount, TimeSpan.FromMilliseconds(-500)));

    [Fact]
    public void AnEmptyAnimationHasNoFrame() =>
        Assert.Equal(-1, AnimatedImage.GetFrameIndex([], AnimatedImage.InfinitePlayCount, TimeSpan.Zero));

    [Fact]
    public void AZeroLengthCycleShowsTheFirstFrame() =>
        Assert.Equal(0, AnimatedImage.GetFrameIndex([TimeSpan.Zero, TimeSpan.Zero], AnimatedImage.InfinitePlayCount, TimeSpan.FromSeconds(1)));

    [Theory]
    [InlineData(0, 100)]
    [InlineData(10, 100)]
    [InlineData(19, 100)]
    [InlineData(20, 20)]
    [InlineData(250, 250)]
    [InlineData(60_000, 60_000)]
    [InlineData(120_000, 60_000)]
    public void FrameDurationsAreNormalized(int milliseconds, int expectedMilliseconds) =>
        Assert.Equal(expectedMilliseconds, AnimatedImage.NormalizeDuration(milliseconds).TotalMilliseconds);
}