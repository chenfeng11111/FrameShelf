namespace FrameShelf.App.Models;

public enum MediaSortField
{
    FileName,
    Size,

    /// <summary>Video length; non-video files and videos without metadata count as zero.</summary>
    Duration,

    LastWriteTime,
    Rating,
    ImportedAt,

    /// <summary>
    /// A shuffled order. <see cref="MediaQuery.RandomSeed"/> decides the permutation, so the list
    /// only moves when a new seed asks for another shuffle.
    /// </summary>
    Random
}

public enum SortDirection
{
    Ascending,
    Descending
}

/// <summary>How a filter that selects several tags combines them.</summary>
public enum TagMatchMode
{
    /// <summary>Media must carry every selected tag.</summary>
    All,

    /// <summary>Media must carry at least one selected tag.</summary>
    Any
}

/// <summary>
/// Filter and sort options for browsing the media of a library. All set options are combined with AND.
/// </summary>
public sealed class MediaQuery
{
    /// <summary>Restricts the result to library files or to referenced files; null means both.</summary>
    public MediaLocationKind? LocationKind { get; init; }

    /// <summary>
    /// Exact folder to show. Must be used together with <see cref="LocationKind"/>:
    /// relative to the library root for library files, absolute for referenced files.
    /// </summary>
    public string? Folder { get; init; }

    /// <summary>
    /// When true, media in subfolders of <see cref="Folder"/> is included. False matches
    /// <see cref="Folder"/> exactly, which is how the folder tree filters its selection.
    /// </summary>
    public bool IncludeSubfolders { get; init; }

    /// <summary>When true, only media with rating 0 is returned.</summary>
    public bool UnratedOnly { get; init; }

    /// <summary>When set, only media with a rating greater than or equal to this value is returned.</summary>
    public int? MinRating { get; init; }

    /// <summary>Tags to filter by; empty means no tag filter.</summary>
    public IReadOnlyList<long> TagIds { get; init; } = [];

    public TagMatchMode TagMatch { get; init; } = TagMatchMode.All;

    /// <summary>Case-insensitive substring matched against the file name.</summary>
    public string? SearchText { get; init; }

    public MediaSortField SortField { get; init; } = MediaSortField.FileName;

    public SortDirection SortDirection { get; init; } = SortDirection.Ascending;

    /// <summary>
    /// Seed of the shuffled order of <see cref="MediaSortField.Random"/>. The same seed always
    /// produces the same order, so a reload that is not a new shuffle — a rename, a tag change, a
    /// keystroke in the search box — leaves the cards where they are. Changing the seed asks for a
    /// different shuffle.
    /// </summary>
    public int RandomSeed { get; init; }
}
