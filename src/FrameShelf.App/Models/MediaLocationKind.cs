namespace FrameShelf.App.Models;

/// <summary>
/// Where a media file lives relative to its library.
/// </summary>
public enum MediaLocationKind
{
    /// <summary>File stored inside the library folder; its path is relative to the library root.</summary>
    Library = 0,

    /// <summary>File left at its original location; its path is absolute.</summary>
    Referenced = 1
}
