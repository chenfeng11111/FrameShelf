namespace FrameShelf.App.Models;

/// <summary>How the top-level folders of the library folder tree are ordered.</summary>
public enum FolderSortMode
{
    /// <summary>Every level is sorted by name (natural order, like Windows Explorer).</summary>
    Name = 0,

    /// <summary>
    /// The top-level folders follow the manual order the user recorded with "置顶"; deeper levels
    /// stay sorted by name.
    /// </summary>
    Manual = 1
}

/// <summary>
/// The folder presentation settings of one library: the sort mode plus the recorded manual order
/// of the top-level library folders (relative paths, first folder first). The manual order is kept
/// while the name order is shown, so switching to "按名称排序" and back restores it.
/// </summary>
public sealed record FolderOrderState(FolderSortMode Mode, IReadOnlyList<string> Folders)
{
    /// <summary>Name order without any recorded manual position.</summary>
    public static FolderOrderState Default { get; } = new(FolderSortMode.Name, []);
}
