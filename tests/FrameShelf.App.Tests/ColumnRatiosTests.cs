using FrameShelf.App.Models;

namespace FrameShelf.App.Tests;

/// <summary>
/// 主窗口的三列以它们所划分宽度的占比形式保存，这样用户拖出的
/// 布局在调整窗口大小和重启后仍能保留。这些占比必须保持在可用
/// 范围内：任何一侧都不能消失，也不能吞掉中间列。
/// </summary>
public sealed class ColumnRatiosTests
{
    [Fact]
    public void TheDefaultLayoutKeepsTheDefaultPixelWidths()
    {
        // 1320 px 的窗口减去边框和两个 5 px 分隔条，就是各列共享的宽度；
        // 默认窗口中三列依次为 260 / 656 / 380。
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
