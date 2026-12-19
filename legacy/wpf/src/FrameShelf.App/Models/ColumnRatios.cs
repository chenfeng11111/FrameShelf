namespace FrameShelf.App.Models;

/// <summary>
/// 主窗口的水平分割，按三栏共同分配到的宽度比例保存（不含分隔条本身）。用比例而非像素，
/// 可在窗口被缩放、最大化或以其他尺寸重新打开时，保持用户拖动出的布局。
/// </summary>
public static class ColumnRatios
{
    /// <summary>
    /// 左栏的默认比例：在默认窗口尺寸 1320 px 下，三栏共分配 1296 px，其中左栏为 260 px。
    /// </summary>
    public const double DefaultLeft = 260d / 1296d;

    /// <summary>右栏的默认比例：同样是 1296 px 中的 380 px。</summary>
    public const double DefaultRight = 380d / 1296d;

    /// <summary>侧栏可保留的最小比例。</summary>
    public const double MinSide = 0.02;

    /// <summary>侧栏可占用的最大比例。</summary>
    public const double MaxSide = 0.85;

    /// <summary>中间栏至少保留的比例，使其不会被压没。</summary>
    public const double MinMiddle = 0.10;

    /// <summary>
    /// 把两个侧栏比例限制到可用的布局：无效值回退到默认值，每个侧栏都保持在
    /// <see cref="MinSide"/> / <see cref="MaxSide"/> 之内；若两者会把中间栏压到小于
    /// <see cref="MinMiddle"/>，则同时按比例缩小。
    /// </summary>
    public static (double Left, double Right) Normalize(double left, double right)
    {
        left = NormalizeSide(left, DefaultLeft);
        right = NormalizeSide(right, DefaultRight);

        var maximum = 1 - MinMiddle;

        if (left + right > maximum)
        {
            var scale = maximum / (left + right);
            left *= scale;
            right *= scale;
        }

        return (left, right);
    }

    /// <summary>
    /// 缺失、不是数字或不为正数的比例视为“未保存”，回退到默认值：损坏的文件不能把某一栏压到最小值。
    /// 仅为极端值的正数比例则会被限制到范围内，因为那是用户亲手拖出来的。
    /// </summary>
    private static double NormalizeSide(double value, double fallback) =>
        double.IsFinite(value) && value > 0 ? Math.Clamp(value, MinSide, MaxSide) : fallback;
}
