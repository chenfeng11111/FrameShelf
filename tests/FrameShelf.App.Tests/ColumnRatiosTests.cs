using FrameShelf.App.Models;

namespace FrameShelf.App.Tests;

/// <summary>
/// The three columns of the main window are stored as shares of the width they divide, so that the
/// layout the user dragged survives a resize and a restart. The shares have to stay inside a usable
/// range: neither side may vanish or swallow the middle column.
/// </summary>
public sealed class ColumnRatiosTests
{
    [Fact]
    public void TheDefaultLayoutKeepsTheDefaultPixelWidths()
    {
        // 1320 px window minus its border and the two 5 px splitters is the width the columns share,
        // and the default window is 260 / 656 / 380 wide.
        const double shared = 1296;
        var (left, right) = ColumnRatios.Normalize(ColumnRatios.DefaultLeft, ColumnRatios.DefaultRight);

        Assert.Equal(260, left * shared, 3);
        Assert.Equal(656, (1 - left - right) * shared, 3);
        Assert.Equal(380, right * shared, 3);
    }

    [Fact]
    public void UsableSharesAreKept()
    {
        var (left, right) = ColumnRatios.Normalize(0.25, 0.3);

        Assert.Equal(0.25, left);
        Assert.Equal(0.3, right);
    }

    [Theory]
    [InlineData(double.NaN)]
    [InlineData(double.PositiveInfinity)]
    [InlineData(double.NegativeInfinity)]
    [InlineData(0)]
    [InlineData(-0.5)]
    public void UnusableSharesFallBackToTheDefaults(double value)
    {
        var (left, right) = ColumnRatios.Normalize(value, value);

        Assert.Equal(ColumnRatios.DefaultLeft, left);
        Assert.Equal(ColumnRatios.DefaultRight, right);
    }

    [Fact]
    public void ASideColumnIsNotAllowedToCollapseOrSwallowTheWindow()
    {
        var (left, right) = ColumnRatios.Normalize(0.001, 2);

        Assert.Equal(ColumnRatios.MinSide, left);
        Assert.Equal(ColumnRatios.MaxSide, right);
    }

    [Fact]
    public void SharesThatLeaveNoMiddleColumnAreScaledDownTogether()
    {
        var (left, right) = ColumnRatios.Normalize(0.6, 0.6);

        Assert.Equal(1 - ColumnRatios.MinMiddle, left + right, 6);
        Assert.Equal(left, right, 6);
    }

    [Fact]
    public void OnlyASingleOversizedSideIsScaledDown()
    {
        var (left, right) = ColumnRatios.Normalize(0.85, 0.5);

        Assert.Equal(1 - ColumnRatios.MinMiddle, left + right, 6);
        Assert.True(left > right);
    }

    [Fact]
    public void TheMiddleColumnAlwaysKeepsItsMinimum()
    {
        foreach (var (left, right) in new[] { (0.9, 0.9), (0.02, 0.02), (0.5, 0.5), (0.8, 0.8) })
        {
            var (normalizedLeft, normalizedRight) = ColumnRatios.Normalize(left, right);

            Assert.True(normalizedLeft > 0);
            Assert.True(normalizedRight > 0);
            Assert.True(1 - normalizedLeft - normalizedRight >= ColumnRatios.MinMiddle - 1e-9);
        }
    }
}
