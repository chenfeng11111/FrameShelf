namespace FrameShelf.App.Models;

/// <summary>
/// 用同一个名字批量重命名资源库文件的结果。
/// </summary>
public sealed class BatchRenameResult
{
    /// <summary>已在磁盘上重命名、且记录已更新的文件。</summary>
    public int RenamedCount { get; init; }

    /// <summary>因属于资源库之外的外部引用而保持原样的条目。</summary>
    public int SkippedCount { get; init; }

    /// <summary>无法重命名的文件，例如因为文件已从磁盘上丢失。</summary>
    public int FailedCount { get; init; }

    public IReadOnlyList<string> Errors { get; init; } = [];
}
