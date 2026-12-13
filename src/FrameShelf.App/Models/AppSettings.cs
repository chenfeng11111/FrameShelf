using System.Text.Json.Serialization;

namespace FrameShelf.App.Models;

/// <summary>
/// Application-level preferences stored outside any library (window, layout, recent libraries).
/// </summary>
public sealed class AppSettings
{
    /// <summary>Default disk space reserved for the thumbnails of one library: 1 GB.</summary>
    public const long DefaultThumbnailCacheLimitBytes = 1024L * 1024 * 1024;

    /// <summary>Share of the duplicate window width taken by the preview by default.</summary>
    public const double DefaultDuplicatePreviewRatio = 0.3134;

    /// <summary>Smallest share the preview of the duplicate window may take.</summary>
    public const double MinDuplicatePreviewRatio = 0.15;

    /// <summary>Largest share the preview of the duplicate window may take.</summary>
    public const double MaxDuplicatePreviewRatio = 0.75;

    public double WindowWidth { get; set; } = 1320;

    public double WindowHeight { get; set; } = 840;

    public double? WindowLeft { get; set; }

    public double? WindowTop { get; set; }

    public bool WindowMaximized { get; set; }

    /// <summary>Share of the window width taken by the left column of the main window.</summary>
    public double LeftColumnRatio { get; set; } = ColumnRatios.DefaultLeft;

    /// <summary>Share of the window width taken by the right column of the main window.</summary>
    public double RightColumnRatio { get; set; } = ColumnRatios.DefaultRight;

    /// <summary>
    /// Pixel width of the left column, written by versions that stored the horizontal split in
    /// pixels. It is converted into <see cref="LeftColumnRatio"/> while the settings are loaded and
    /// cleared afterwards, so it is never written back.
    /// </summary>
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public double? LeftColumnWidth { get; set; }

    /// <summary>Pixel width of the right column; see <see cref="LeftColumnWidth"/>.</summary>
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public double? RightColumnWidth { get; set; }

    /// <summary>
    /// Share of the duplicate window width taken by the preview, so that the divider the user
    /// dragged is restored. Both columns of that window are proportional, so the share holds at
    /// every window size.
    /// </summary>
    public double DuplicatePreviewRatio { get; set; } = DefaultDuplicatePreviewRatio;

    /// <summary>Share of the left column height taken by the folder tree (0-1).</summary>
    public double LeftTopRatio { get; set; } = 0.6;

    /// <summary>Share of the right column height taken by the preview (0-1).</summary>
    public double RightTopRatio { get; set; } = 0.6;

    public int ItemsPerRow { get; set; } = BrowseZoom.DefaultItemsPerRow;

    public string? FfmpegPath { get; set; }

    /// <summary>
    /// Playback speed of the video preview, as a multiple of normal speed (see
    /// <see cref="PlaybackRates.Supported"/>). It is remembered so that the next session starts at
    /// the speed the user picked.
    /// </summary>
    public double PlaybackRate { get; set; } = PlaybackRates.Normal;

    /// <summary>
    /// The application's single rating note. It is shared by every media item and every library and
    /// is shown when hovering the rating note button in the detail panel.
    /// </summary>
    public string RatingNote { get; set; } = string.Empty;

    /// <summary>
    /// Maximum disk space used by the thumbnails cached inside one library, in bytes. The least
    /// recently used thumbnails are deleted when the cache grows beyond it.
    /// </summary>
    /// <remarks>Zero disables the limit; a negative value falls back to the default.</remarks>
    public long ThumbnailCacheLimitBytes { get; set; } = DefaultThumbnailCacheLimitBytes;

    public List<RecentLibrary> RecentLibraries { get; set; } = [];

    /// <summary>
    /// Sizes of the resizable dialogs, keyed by a stable id per dialog. A dialog reopened after a
    /// restart gets the size it was closed with; the size is clamped to the window minimum and to
    /// the work area when it is applied.
    /// </summary>
    public Dictionary<string, WindowSize> DialogSizes { get; set; } = new(StringComparer.OrdinalIgnoreCase);
}

public sealed class RecentLibrary
{
    public string Path { get; set; } = string.Empty;

    public string Name { get; set; } = string.Empty;

    public DateTimeOffset LastOpened { get; set; }
}

/// <summary>The outer size of a window, in device-independent pixels.</summary>
public sealed class WindowSize
{
    public double Width { get; set; }

    public double Height { get; set; }
}
