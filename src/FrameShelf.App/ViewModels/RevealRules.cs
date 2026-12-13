using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 决定文件夹树的哪个节点展示某个媒体项，以及树能否选中该节点。
/// 库内文件记录的是相对于资源库根目录的文件夹，外部引用文件记录的是绝对路径。
/// 资源库根目录没有自己的节点：其中的媒体会连同所有其他文件夹一起在「全部媒体」中显示，
/// 因此直接存放在根目录下的文件无法在树中定位。
/// </summary>
internal static class RevealRules
{
    /// <summary>
    /// 展示 <paramref name="record"/> 的树节点。类型为 null 表示选中「全部媒体」，
    /// 对于直接存放在资源库根目录下的文件，答案同样是它。
    /// </summary>
    public static (MediaLocationKind? Kind, string? Folder) Target(MediaRecord record)
    {
        ArgumentNullException.ThrowIfNull(record);

        var kind = record.LocationKind == MediaLocationKind.Library && record.Folder.Length == 0
            ? (MediaLocationKind?)null
            : record.LocationKind;

        return (kind, kind is null ? null : record.Folder);
    }

    /// <summary>
    /// 当选中 <paramref name="record"/> 所在的文件夹会改变树时为 true：位于根目录的库内文件没有
    /// 自己的节点，没有文件夹的外部引用文件同样没有。
    /// </summary>
    public static bool CanReveal(MediaRecord record) => Target(record).Folder is { Length: > 0 };

    /// <summary>详情面板中显示的文件夹名称。</summary>
    public static string FolderLabel(MediaRecord record)
    {
        ArgumentNullException.ThrowIfNull(record);

        if (record.Folder.Length > 0)
        {
            return record.Folder;
        }

        return record.LocationKind == MediaLocationKind.Library ? "资源库根目录" : "—";
    }
}
