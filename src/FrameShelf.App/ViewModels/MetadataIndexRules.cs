using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 决定后台时长提取可以读取哪些视图中的视频文件。只有按时长排序时才需要时长，
/// 并且只有真实的文件夹才有视频可读：「全部媒体」和「外部引用」都是跨文件夹的汇总视图。
/// </summary>
internal static class MetadataIndexRules
{
    /// <summary>
    /// 返回需要测量视频时长的文件夹；当浏览区按其他字段排序，或所选节点没有自己的文件夹时，
    /// 返回 null，表示不允许读取任何内容。
    /// </summary>
    public static (MediaLocationKind Kind, string Folder)? ResolveScope(
        MediaSortField sortField,
        MediaLocationKind? locationKind,
        string? folder)
    {
        if (sortField != MediaSortField.Duration || locationKind is not { } kind)
        {
            return null;
        }

        if (string.IsNullOrEmpty(folder))
        {
            return null;
        }

        return (kind, folder);
    }
}
