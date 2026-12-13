namespace FrameShelf.App.Models;

/// <summary>资源库文件夹树中顶层文件夹的排序方式。</summary>
public enum FolderSortMode
{
    /// <summary>每一层级都按名称排序（自然排序，与 Windows 资源管理器一致）。</summary>
    Name = 0,

    /// <summary>
    /// 顶层文件夹按用户通过「置顶」记录下来的手动顺序排列；更深层级仍按名称排序。
    /// </summary>
    Manual = 1
}

/// <summary>
/// 单个资源库的文件夹呈现设置：排序方式，加上已记录的顶层资源库文件夹手动顺序
/// （相对路径，排在前面的文件夹在前）。显示名称排序时仍会保留该手动顺序，
/// 因此切换到「按名称排序」再切回即可恢复。
/// </summary>
public sealed record FolderOrderState(FolderSortMode Mode, IReadOnlyList<string> Folders)
{
    /// <summary>未记录任何手动位置的名称排序。</summary>
    public static FolderOrderState Default { get; } = new(FolderSortMode.Name, []);
}
