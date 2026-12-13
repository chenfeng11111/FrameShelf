namespace FrameShelf.App.Models;

/// <summary>
/// Application-level preferences stored outside any library (window, layout, recent libraries).
/// </summary>
public sealed class AppSettings
{
    /// <summary>Default disk space reserved for the thumbnails of one library: 1 GB.</summary>
    public const long DefaultThumbnailCacheLimitBytes = 1024L * 1024 * 1024;

    public double WindowWidth { get; set; } = 1320;

    public double WindowHeight { get; set; } = 840;

    public double? WindowLeft { get; set; }

    public double? WindowTop { get; set; }

    public bool WindowMaximized { get; set; }

    public double LeftColumnWidth { get; set; } = 260;

    public double RightColumnWidth { get; set; } = 380;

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
