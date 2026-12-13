namespace FrameShelf.App.Models;

/// <summary>
/// 从磁盘删除媒体项的文件、以便移除其记录的结果。
/// </summary>
public sealed class MediaRemovalResult
{
    /// <summary>
    /// 记录可以被移除的 id：文件刚刚被删除、此前已不在磁盘上，或者该媒体项是外部引用、
    /// 其文件永远不会被改动。
    /// </summary>
    public IReadOnlyList<long> RemovableIds { get; init; } = [];

    /// <summary>无法删除的文件，格式为「文件名：原因」；这些文件的记录会保留。</summary>
    public IReadOnlyList<string> Failures { get; init; } = [];
}
