namespace FrameShelf.App.Models;

/// <summary>How imported files are handled.</summary>
public enum ImportMode
{
    /// <summary>Copy the files into the library folder.</summary>
    Copy,

    /// <summary>Leave the files where they are and only record their paths.</summary>
    Reference,

    /// <summary>Move the files into the library folder; the originals are removed from their location.</summary>
    Move
}

public sealed class ImportRequest
{
    /// <summary>Files and folders selected by the user.</summary>
    public required IReadOnlyList<string> SourcePaths { get; init; }

    public required ImportMode Mode { get; init; }

    /// <summary>
    /// Library-relative folder that receives copied or moved files; null or empty means the library root.
    /// Ignored for <see cref="ImportMode.Reference"/> and for sources already inside the library.
    /// </summary>
    public string? TargetFolder { get; init; }

    public bool Recursive { get; init; } = true;
}

public sealed class ImportProgress
{
    public int ProcessedFiles { get; init; }

    public int TotalFiles { get; init; }

    public long CopiedBytes { get; init; }

    public long TotalBytes { get; init; }

    public string? CurrentFile { get; init; }
}

public sealed class ImportResult
{
    /// <summary>Files registered in the library.</summary>
    public int ImportedCount { get; init; }

    /// <summary>Files left out because they are already in the library or an identical copy exists.</summary>
    public int SkippedCount { get; init; }

    public int FailedCount { get; init; }

    /// <summary>Per-file failures and notes about files that were left in place.</summary>
    public IReadOnlyList<string> Errors { get; init; } = [];
}
