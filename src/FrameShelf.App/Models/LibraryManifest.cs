namespace FrameShelf.App.Models;

/// <summary>
/// <c>.frameshelf/library.json</c> 的内容；该文件存在即表示某个文件夹是一个资源库。
/// </summary>
public sealed class LibraryManifest
{
    public int FormatVersion { get; set; } = Library.CurrentFormatVersion;

    public string Name { get; set; } = string.Empty;

    public DateTimeOffset CreatedAt { get; set; }
}
