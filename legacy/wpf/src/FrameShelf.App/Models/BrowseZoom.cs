namespace FrameShelf.App.Models;

/// <summary>
/// 媒体浏览区的缩放范围，以每行显示的条目数表示。
/// </summary>
public static class BrowseZoom
{
    /// <summary>最大缩放：每行两个条目。</summary>
    public const int MinItemsPerRow = 2;

    /// <summary>最小缩放：每行十个条目。</summary>
    public const int MaxItemsPerRow = 10;

    public const int DefaultItemsPerRow = 5;

    public static int Clamp(int itemsPerRow) => Math.Clamp(itemsPerRow, MinItemsPerRow, MaxItemsPerRow);
}
