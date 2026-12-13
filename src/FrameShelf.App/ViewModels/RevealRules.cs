using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// Decides which node of the folder tree shows a media item, and whether the tree can select it at
/// all. Library files record their folder relative to the library root, referenced files an absolute
/// path. The library root has no node of its own: "全部媒体" is shown for its media, together with
/// every other folder, so a file stored directly in the root cannot be located in the tree.
/// </summary>
internal static class RevealRules
{
    /// <summary>
    /// The tree node that shows <paramref name="record"/>. A null kind selects "全部媒体", which is
    /// also the answer for a file stored directly in the library root.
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
    /// True when selecting the folder of <paramref name="record"/> changes the tree: a library file in
    /// the root has no node of its own, and neither has a referenced file without a folder.
    /// </summary>
    public static bool CanReveal(MediaRecord record) => Target(record).Folder is { Length: > 0 };

    /// <summary>The folder as named in the detail panel.</summary>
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
