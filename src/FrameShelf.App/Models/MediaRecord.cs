using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// A media item registered in a library (one row of the media table).
/// </summary>
public sealed class MediaRecord
{
    public long Id { get; init; }

    public MediaLocationKind LocationKind { get; init; }

    /// <summary>
    /// Relative to the library root for <see cref="MediaLocationKind.Library"/>,
    /// absolute for <see cref="MediaLocationKind.Referenced"/>.
    /// </summary>
    public required string StoredPath { get; init; }

    /// <summary>Directory part of <see cref="StoredPath"/>; empty for the library root.</summary>
    public required string Folder { get; init; }

    public required string FileName { get; init; }

    public MediaKind Kind { get; init; }

    public long SizeBytes { get; init; }

    public DateTimeOffset LastWriteTime { get; init; }

    public DateTimeOffset ImportedAt { get; init; }

    /// <summary>0 means unrated, otherwise 1-5.</summary>
    public int Rating { get; init; }

    public string ResolvePath(string libraryRoot) =>
        LocationKind == MediaLocationKind.Library
            ? Path.Combine(libraryRoot, StoredPath)
            : StoredPath;
}
