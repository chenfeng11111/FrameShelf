namespace FrameShelf.App.Models;

/// <summary>
/// Content of <c>.frameshelf/library.json</c>; its presence marks a folder as a library.
/// </summary>
public sealed class LibraryManifest
{
    public int FormatVersion { get; set; } = Library.CurrentFormatVersion;

    public string Name { get; set; } = string.Empty;

    public DateTimeOffset CreatedAt { get; set; }
}
