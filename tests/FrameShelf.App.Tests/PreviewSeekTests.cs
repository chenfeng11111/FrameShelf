using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class PreviewSeekTests
{
    [Theory]
    [InlineData(10_000, 60_000, 5, 15_000)]
    [InlineData(10_000, 60_000, -5, 5_000)]
    [InlineData(1_000, 60_000, -5, 0)]
    [InlineData(58_000, 60_000, 5, 59_999)]
    [InlineData(10_000, 60_000, 0.5, 10_500)]
    [InlineData(10_000, 60_000, 0, 10_000)]
    [InlineData(-1, 60_000, 5, 5_000)]
    [InlineData(-1, 60_000, -5, 0)]
    public void RelativeJumpsStayInsideTheMedia(long time, long length, double seconds, long expected) =>
        Assert.Equal(expected, PreviewViewModel.GetSeekTarget(time, length, seconds));

    [Fact]
    public void TheSeekStepIsFiveSeconds() => Assert.Equal(5, PreviewViewModel.SeekStepSeconds);
}