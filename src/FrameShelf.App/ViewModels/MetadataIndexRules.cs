using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// Decides for which view the background duration extraction may read video files. A duration is
/// only needed by the duration sort, and only a real folder has videos to read: "全部媒体" and
/// "外部引用" are summaries that span folders.
/// </summary>
internal static class MetadataIndexRules
{
    /// <summary>
    /// Returns the folder whose videos have to be measured, or null when nothing may be read because
    /// the browser is sorted by something else or the selected node has no folder of its own.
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
