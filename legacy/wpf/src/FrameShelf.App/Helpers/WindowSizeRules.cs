namespace FrameShelf.App.Helpers;

/// <summary>
/// 决定可调整大小的窗口重新打开时使用哪个尺寸。尺寸来自设置文件，因此可能已经过时或
/// 来自别的环境：在大显示器上保存的宽度不能把窗口挤出更小的屏幕，小于窗口最小值的数值
/// 也不能让它无法使用。这些规则是纯函数，因此无需窗口即可测试。
/// </summary>
public static class WindowSizeRules
{
    /// <summary>窗口未声明最小值时使用的最小宽度。</summary>
    public const double FallbackMinWidth = 200;

    /// <summary>窗口未声明最小值时使用的最小高度。</summary>
    public const double FallbackMinHeight = 150;

    /// <summary>
    /// 把保存的尺寸裁剪到窗口允许的范围内。当保存的尺寸完全不可用时（缺失、为零、为负或
    /// 不是数字）返回 <c>false</c>，此时窗口保留它自己声明的尺寸。
    /// </summary>
    /// <param name="width">保存的宽度。</param>
    /// <param name="height">保存的高度。</param>
    /// <param name="minWidth">窗口的 <c>MinWidth</c>；窗口未声明时为非正值。</param>
    /// <param name="minHeight">窗口的 <c>MinHeight</c>；窗口未声明时为非正值。</param>
    /// <param name="maxWidth">允许的最大宽度（工作区）；不受限时为无穷大。</param>
    /// <param name="maxHeight">允许的最大高度（工作区）；不受限时为无穷大。</param>
    /// <param name="clampedWidth">用于打开的宽度。</param>
    /// <param name="clampedHeight">用于打开的高度。</param>
    public static bool TryClamp(
        double width,
        double height,
        double minWidth,
        double minHeight,
        double maxWidth,
        double maxHeight,
        out double clampedWidth,
        out double clampedHeight)
    {
        clampedWidth = 0;
        clampedHeight = 0;

        if (!double.IsFinite(width) || !double.IsFinite(height) || width <= 0 || height <= 0)
        {
            return false;
        }

        var minimumWidth = NormalizeMinimum(minWidth, FallbackMinWidth);
        var minimumHeight = NormalizeMinimum(minHeight, FallbackMinHeight);

        // 比最小值更小的工作区不能压过最小值：窗口会保留其最小值，使内容仍然可达，
        // 用户也仍然能调整它的大小。
        var maximumWidth = double.IsFinite(maxWidth) && maxWidth > 0
            ? Math.Max(maxWidth, minimumWidth)
            : double.PositiveInfinity;
        var maximumHeight = double.IsFinite(maxHeight) && maxHeight > 0
            ? Math.Max(maxHeight, minimumHeight)
            : double.PositiveInfinity;

        clampedWidth = Math.Clamp(width, minimumWidth, maximumWidth);
        clampedHeight = Math.Clamp(height, minimumHeight, maximumHeight);

        return true;
    }

    private static double NormalizeMinimum(double value, double fallback) =>
        double.IsFinite(value) && value > 0 ? value : fallback;
}
