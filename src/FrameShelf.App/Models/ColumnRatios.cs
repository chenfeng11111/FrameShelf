namespace FrameShelf.App.Models;

/// <summary>
/// Horizontal split of the main window, stored as shares of the width the three columns divide
/// between them (the splitters are not part of it). Shares instead of pixels keep the layout the
/// user dragged when the window is resized, maximized, or reopened at another size.
/// </summary>
public static class ColumnRatios
{
    /// <summary>
    /// Default share of the left column: 260 px of the 1296 px the columns share in a 1320 px
    /// window, which is the default window size.
    /// </summary>
    public const double DefaultLeft = 260d / 1296d;

    /// <summary>Default share of the right column: 380 px of the same 1296 px.</summary>
    public const double DefaultRight = 380d / 1296d;

    /// <summary>Smallest share a side column may keep.</summary>
    public const double MinSide = 0.02;

    /// <summary>Largest share a side column may take.</summary>
    public const double MaxSide = 0.85;

    /// <summary>Share the middle column keeps at least, so that it never collapses.</summary>
    public const double MinMiddle = 0.10;

    /// <summary>
    /// Clamps two side shares into a usable layout: invalid values fall back to the defaults, each
    /// side stays within <see cref="MinSide"/> / <see cref="MaxSide"/>, and both are scaled down
    /// together when they would leave the middle column less than <see cref="MinMiddle"/>.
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
    /// A share that is missing, not a number, or not positive counts as "not stored" and falls back
    /// to the default: a corrupted file must not collapse a column to its minimum. A positive share
    /// that is merely extreme is clamped instead, because it is what the user dragged.
    /// </summary>
    private static double NormalizeSide(double value, double fallback) =>
        double.IsFinite(value) && value > 0 ? Math.Clamp(value, MinSide, MaxSide) : fallback;
}
