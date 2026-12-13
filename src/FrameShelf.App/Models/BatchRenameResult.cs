namespace FrameShelf.App.Models;

/// <summary>
/// Outcome of renaming a batch of library files with one name.
/// </summary>
public sealed class BatchRenameResult
{
    /// <summary>Files that were renamed on disk and whose records were updated.</summary>
    public int RenamedCount { get; init; }

    /// <summary>Items left alone because they are referenced files outside the library.</summary>
    public int SkippedCount { get; init; }

    /// <summary>Files that could not be renamed, e.g. because they are missing from disk.</summary>
    public int FailedCount { get; init; }

    public IReadOnlyList<string> Errors { get; init; } = [];
}
