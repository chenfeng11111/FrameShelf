namespace FrameShelf.App.Models;

/// <summary>
/// Outcome of deleting the files of media items from disk so that their records can be removed.
/// </summary>
public sealed class MediaRemovalResult
{
    /// <summary>
    /// Ids whose record can be removed: the file was deleted now, was already gone from disk, or the
    /// item is an external reference whose file is never touched.
    /// </summary>
    public IReadOnlyList<long> RemovableIds { get; init; } = [];

    /// <summary>Files that could not be deleted, formatted as "file name：reason"; their records stay.</summary>
    public IReadOnlyList<string> Failures { get; init; } = [];
}
