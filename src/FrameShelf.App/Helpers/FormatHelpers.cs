using System.Globalization;

namespace FrameShelf.App.Helpers;

/// <summary>Formatting helpers shared by the media cards and the detail panel.</summary>
public static class FormatHelpers
{
    /// <summary>Formats a byte count with binary units, for example <c>12.4 MB</c>.</summary>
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

    /// <summary>Formats a duration as <c>hh:mm:ss</c> or <c>mm:ss</c> for short clips.</summary>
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

    /// <summary>Formats a bit rate given in bits per second.</summary>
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

    /// <summary>Formats a frame rate with up to two decimals.</summary>
    public static string FormatFrameRate(double? framesPerSecond) =>
        framesPerSecond is not { } frameRate || frameRate <= 0
            ? "—"
            : string.Create(CultureInfo.InvariantCulture, $"{frameRate:0.##} fps");

    /// <summary>Formats a resolution, or returns an em dash when either side is unknown.</summary>
    public static string FormatResolution(int? width, int? height) =>
        width is > 0 && height is > 0
            ? string.Create(CultureInfo.InvariantCulture, $"{width} × {height}")
            : "—";

    /// <summary>Formats a local timestamp used in cards and the detail panel.</summary>
    public static string FormatTimestamp(DateTimeOffset value) =>
        value.ToLocalTime().ToString("yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture);

    /// <summary>
    /// Formats a playback position given in milliseconds as <c>mm:ss</c>, or <c>h:mm:ss</c> for
    /// media longer than an hour. Negative values (an unknown position) become <c>00:00</c>.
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
