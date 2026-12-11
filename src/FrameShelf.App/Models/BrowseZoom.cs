namespace FrameShelf.App.Models;

/// <summary>
/// Zoom limits of the media browser, expressed as the number of items shown per row.
/// </summary>
public static class BrowseZoom
{
    /// <summary>Largest zoom: three items per row.</summary>
    public const int MinItemsPerRow = 3;

    /// <summary>Smallest zoom: ten items per row.</summary>
    public const int MaxItemsPerRow = 10;

    public const int DefaultItemsPerRow = 5;

    public static int Clamp(int itemsPerRow) => Math.Clamp(itemsPerRow, MinItemsPerRow, MaxItemsPerRow);
}
