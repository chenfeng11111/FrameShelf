namespace FrameShelf.App.Models;

/// <summary>
/// 把媒体移动到另一个资源库文件夹的结果。
/// </summary>
public sealed class MoveResult
{
    /// <summary>已移动并已更新记录的文件数。</summary>
    public int MovedCount { get; init; }

    /// <summary>因为属于外部引用文件、或已经位于目标文件夹而保持原位的项数。</summary>
    public int SkippedCount { get; init; }

    public int FailedCount { get; init; }

    public IReadOnlyList<string> Errors { get; init; } = [];
}
