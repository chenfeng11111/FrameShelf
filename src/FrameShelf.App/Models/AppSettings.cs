namespace FrameShelf.App.Models;

/// <summary>
/// Application-level preferences stored outside any library (window, layout, recent libraries).
/// </summary>
public sealed class AppSettings
{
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

    public List<RecentLibrary> RecentLibraries { get; set; } = [];
}

public sealed class RecentLibrary
{
    public string Path { get; set; } = string.Empty;

    public string Name { get; set; } = string.Empty;

    public DateTimeOffset LastOpened { get; set; }
}
