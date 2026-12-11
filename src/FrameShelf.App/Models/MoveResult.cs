namespace FrameShelf.App.Models;

/// <summary>
/// Outcome of moving media into another library folder.
/// </summary>
public sealed class MoveResult
{
    /// <summary>Files that were moved and whose records were updated.</summary>
    public int MovedCount { get; init; }

    /// <summary>Items left in place because they are referenced files or already in the target folder.</summary>
    public int SkippedCount { get; init; }

    public int FailedCount { get; init; }

    public IReadOnlyList<string> Errors { get; init; } = [];
}
