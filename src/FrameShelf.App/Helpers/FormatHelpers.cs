using System.Globalization;

namespace FrameShelf.App.Helpers;

/// <summary>媒体卡片和详情面板共用的格式化辅助方法。</summary>
public static class FormatHelpers
{
    /// <summary>按二进制单位格式化字节数，例如 <c>12.4 MB</c>。</summary>
    public static string FormatSize(long bytes)
    {
        if (bytes < 0)
        {
            return "—";
        }

        string[] units = ["B", "KB", "MB", "GB", "TB"];
        double value = bytes;
        var unit = 0;

        while (value >= 1024 && unit < units.Length - 1)
        {
            value /= 1024;
            unit++;
        }

        return unit == 0
            ? string.Create(CultureInfo.InvariantCulture, $"{bytes} {units[unit]}")
            : string.Create(CultureInfo.InvariantCulture, $"{value:0.#} {units[unit]}");
    }

    /// <summary>把时长格式化为 <c>hh:mm:ss</c>，较短的片段用 <c>mm:ss</c>。</summary>
    public static string FormatDuration(TimeSpan duration)
    {
        if (duration < TimeSpan.Zero)
        {
            return "—";
        }

        return duration.TotalHours >= 1
            ? string.Create(
                CultureInfo.InvariantCulture,
                $"{(int)duration.TotalHours:00}:{duration.Minutes:00}:{duration.Seconds:00}")
            : string.Create(
                CultureInfo.InvariantCulture,
                $"{duration.Minutes:00}:{duration.Seconds:00}");
    }

    /// <summary>格式化以每秒比特数给出的码率。</summary>
    public static string FormatBitrate(long? bitsPerSecond)
    {
        if (bitsPerSecond is not { } bitrate || bitrate <= 0)
        {
            return "—";
        }

        if (bitrate >= 1_000_000)
        {
            return string.Create(CultureInfo.InvariantCulture, $"{bitrate / 1_000_000.0:0.##} Mbps");
        }

        return string.Create(CultureInfo.InvariantCulture, $"{bitrate / 1_000.0:0.#} kbps");
    }

    /// <summary>格式化帧率，最多保留两位小数。</summary>
    public static string FormatFrameRate(double? framesPerSecond) =>
        framesPerSecond is not { } frameRate || frameRate <= 0
            ? "—"
            : string.Create(CultureInfo.InvariantCulture, $"{frameRate:0.##} fps");

    /// <summary>格式化分辨率；只要有一边未知就返回破折号。</summary>
    public static string FormatResolution(int? width, int? height) =>
        width is > 0 && height is > 0
            ? string.Create(CultureInfo.InvariantCulture, $"{width} × {height}")
            : "—";

    /// <summary>格式化卡片和详情面板中使用的本地时间戳。</summary>
    public static string FormatTimestamp(DateTimeOffset value) =>
        value.ToLocalTime().ToString("yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture);

    /// <summary>
    /// 把以毫秒给出的播放位置格式化为 <c>mm:ss</c>，时长超过一小时的媒体用 <c>h:mm:ss</c>。
    /// 负值（未知位置）会显示为 <c>00:00</c>。
    /// </summary>
    public static string FormatTime(long milliseconds)
    {
        if (milliseconds < 0)
        {
            return "00:00";
        }

        var span = TimeSpan.FromMilliseconds(milliseconds);

        return span.TotalHours >= 1
            ? string.Create(
                CultureInfo.InvariantCulture,
                $"{(int)span.TotalHours}:{span.Minutes:00}:{span.Seconds:00}")
            : string.Create(
                CultureInfo.InvariantCulture,
                $"{span.Minutes:00}:{span.Seconds:00}");
    }
}
