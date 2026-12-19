using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// 在资源库中登记的媒体项（媒体表中的一行）。
/// </summary>
public sealed class MediaRecord
{
    public long Id { get; init; }

    public MediaLocationKind LocationKind { get; init; }

    /// <summary>
    /// <see cref="MediaLocationKind.Library"/> 时相对于资源库根目录，
    /// <see cref="MediaLocationKind.Referenced"/> 时为绝对路径。
    /// </summary>
    public required string StoredPath { get; init; }

    /// <summary><see cref="StoredPath"/> 的目录部分；位于资源库根目录时为空。</summary>
    public required string Folder { get; init; }

    public required string FileName { get; init; }

    public MediaKind Kind { get; init; }

    public long SizeBytes { get; init; }

    public DateTimeOffset LastWriteTime { get; init; }

    public DateTimeOffset ImportedAt { get; init; }

    /// <summary>0 表示未评分，否则为 1-5。</summary>
    public int Rating { get; init; }

    public string ResolvePath(string libraryRoot) =>
        LocationKind == MediaLocationKind.Library
            ? Path.Combine(libraryRoot, StoredPath)
            : StoredPath;
}
