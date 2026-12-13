using FrameShelf.App.Helpers;

namespace FrameShelf.App.Tests;

/// <summary>
/// A dialog reopens with the size it was closed with. That stored size is clamped before it is
/// applied: it must never shrink below the window minimum or grow past the screen.
/// </summary>
public sealed class WindowSizeRulesTests
{
    [Theory]
    [InlineData(0, 900)]
    [InlineData(1360, 0)]
    [InlineData(-1360, 900)]
    [InlineData(double.NaN, 900)]
    [InlineData(1360, double.PositiveInfinity)]
    [InlineData(double.NegativeInfinity, 900)]
    public void UnusableSizesAreRejected(double width, double height)
    {
        Assert.False(WindowSizeRules.TryClamp(
            width, height, 1000, 640, 1920, 1040, out var clampedWidth, out var clampedHeight));
        Assert.Equal(0, clampedWidth);
        Assert.Equal(0, clampedHeight);
    }

    [Fact]
    public void AStoredSizeThatFitsIsKept()
    {
        Assert.True(WindowSizeRules.TryClamp(
            1360, 900, 1000, 640, 1920, 1040, out var width, out var height));

        Assert.Equal(1360, width);
        Assert.Equal(900, height);
    }

    [Fact]
    public void AStoredSizeLargerThanTheScreenIsShrunkToIt()
    {
        Assert.True(WindowSizeRules.TryClamp(
            2600, 1600, 1000, 640, 1920, 1040, out var width, out var height));

        Assert.Equal(1920, width);
        Assert.Equal(1040, height);
    }

    [Fact]
    public void AStoredSizeSmallerThanTheMinimumIsGrownToIt()
    {
        Assert.True(WindowSizeRules.TryClamp(
            320, 240, 1000, 640, 1920, 1040, out var width, out var height));

        Assert.Equal(1000, width);
        Assert.Equal(640, height);
    }

    [Fact]
    public void TheMinimumWinsOverAScreenThatIsSmallerThanIt()
    {
        Assert.True(WindowSizeRules.TryClamp(
            1500, 900, 1000, 640, 800, 500, out var width, out var height));

        Assert.Equal(1000, width);
        Assert.Equal(640, height);
    }

    [Fact]
    public void AWindowWithoutMinimumFallsBackToTheDefaults()
    {
        Assert.True(WindowSizeRules.TryClamp(
            120, 100, double.NaN, 0, double.PositiveInfinity, double.PositiveInfinity,
            out var width, out var height));

        Assert.Equal(WindowSizeRules.FallbackMinWidth, width);
        Assert.Equal(WindowSizeRules.FallbackMinHeight, height);
    }

    [Fact]
    public void MissingMaximumsDoNotBoundTheSize()
    {
        Assert.True(WindowSizeRules.TryClamp(
            1920, 1080, 1000, 640, double.NaN, 0, out var width, out var height));

        Assert.Equal(1920, width);
        Assert.Equal(1080, height);
    }
}
