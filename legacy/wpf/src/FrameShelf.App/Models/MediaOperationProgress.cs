namespace FrameShelf.App.Models;

/// <summary>遍历媒体文件列表的批量操作的进度。</summary>
/// <param name="Total">该操作被要求处理的文件数。</param>
/// <param name="Completed">目前已处理的文件数，包括跳过和失败的文件。</param>
public readonly record struct MediaOperationProgress(int Total, int Completed);