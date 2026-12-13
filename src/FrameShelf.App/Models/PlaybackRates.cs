using System.Globalization;

namespace FrameShelf.App.Models;

/// <summary>
/// 为视频提供的播放速度，以正常速度的倍数表示。LibVLC 接受大约 0.25× 到 4× 之间的任意速率；
/// 预览只提供用户实际会选用的那几档速度。
/// </summary>
public static class PlaybackRates
{
    /// <summary>正常速度；未选择其他速度时使用。</summary>
    public const double Normal = 1.0;

    /// <summary>预览速度选择器提供的速度，最慢的排在最前。</summary>
    public static IReadOnlyList<double> Supported { get; } = [0.5, 0.75, Normal, 1.25, 1.5, 2];

    /// <summary>
    /// 把已保存或计算出的速度映射为最接近的可用速度。缺失或无效的值（零、负数、NaN 或无穷大）
    /// 会被换成 <see cref="Normal"/>，而不是一个播放器会拒绝的速度。
    /// </summary>
    public static double Normalize(double rate)
    {
        if (double.IsNaN(rate) || double.IsInfinity(rate) || rate <= 0)
        {
            return Normal;
        }

        var closest = Normal;
        var distance = double.MaxValue;

        foreach (var supported in Supported)
        {
            var difference = Math.Abs(supported - rate);

            if (difference < distance)
            {
                distance = difference;
                closest = supported;
            }
        }

        return closest;
    }

    /// <summary>速度的显示文本，例如 <c>1.25×</c>。始终使用点作为小数分隔符。</summary>
    public static string Format(double rate) =>
        rate.ToString("0.##", CultureInfo.InvariantCulture) + "×";
}
