namespace FrameShelf.App.Helpers;

/// <summary>
/// Decides which size a resizable window reopens with. The size is read from the settings file, so
/// it can be stale or foreign: a width saved on a large monitor must not push the window off a
/// smaller screen, and a value smaller than the window minimum must not make it unusable. The rules
/// are pure so that they can be tested without a window.
/// </summary>
public static class WindowSizeRules
{
    /// <summary>Minimum width used when the window does not declare one.</summary>
    public const double FallbackMinWidth = 200;

    /// <summary>Minimum height used when the window does not declare one.</summary>
    public const double FallbackMinHeight = 150;

    /// <summary>
    /// Clamps a stored size into the window's allowed range. Returns <c>false</c> when the stored
    /// size cannot be used at all (missing, zero, negative or not a number), which means the window
    /// keeps the size it declares itself.
    /// </summary>
    /// <param name="width">Stored width.</param>
    /// <param name="height">Stored height.</param>
    /// <param name="minWidth">The window's <c>MinWidth</c>, or a non-positive value when it has none.</param>
    /// <param name="minHeight">The window's <c>MinHeight</c>, or a non-positive value when it has none.</param>
    /// <param name="maxWidth">The widest size allowed (the work area); infinite when unbounded.</param>
    /// <param name="maxHeight">The tallest size allowed (the work area); infinite when unbounded.</param>
    /// <param name="clampedWidth">The size to open with.</param>
    /// <param name="clampedHeight">The size to open with.</param>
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

        // A work area smaller than the minimum must not win over it: the window keeps its minimum
        // so that its content stays reachable and the user can still resize it.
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
