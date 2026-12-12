using System.Globalization;

namespace FrameShelf.App.Models;

/// <summary>
/// Playback speeds offered for videos, expressed as multiples of normal speed. LibVLC accepts any
/// rate between roughly 0.25× and 4×; the preview only offers the speeds people actually pick.
/// </summary>
public static class PlaybackRates
{
    /// <summary>Normal speed, used when no other speed was chosen.</summary>
    public const double Normal = 1.0;

    /// <summary>The speeds offered by the preview speed selector, slowest first.</summary>
    public static IReadOnlyList<double> Supported { get; } = [0.5, 0.75, Normal, 1.25, 1.5, 2];

    /// <summary>
    /// Maps a stored or computed speed to the closest offered speed. A missing or invalid value
    /// (zero, negative, NaN or infinite) becomes <see cref="Normal"/> instead of a speed the player
    /// would reject.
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

    /// <summary>Label of a speed, for example <c>1.25×</c>. Always uses a dot as decimal separator.</summary>
    public static string Format(double rate) =>
        rate.ToString("0.##", CultureInfo.InvariantCulture) + "×";
}
