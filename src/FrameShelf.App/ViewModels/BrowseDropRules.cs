using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// Decides which paths of a drag-and-drop operation from outside the application the browser can
/// import. A path is usable when it is a folder — the import scanner finds the media inside it — or
/// a file whose extension is a supported image or video format.
/// </summary>
public static class BrowseDropRules
{
    /// <summary>Returns the paths that can be imported, in drop order and without duplicates.</summary>
    public static IReadOnlyList<string> AcceptedPaths(IEnumerable<string?>? droppedPaths)
    {
        if (droppedPaths is null)
        {
            return [];
        }

        var accepted = new List<string>();

        // Explorer happily puts the same file into the payload twice, and dropping a folder next to
        // one of its files would otherwise import that file twice as well. The importer also drops
        // duplicates, but the drop hint would count them.
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        foreach (var droppedPath in droppedPaths)
        {
            var path = droppedPath?.Trim();

            if (string.IsNullOrEmpty(path) || !seen.Add(path))
            {
                continue;
            }

            if (IsImportable(path))
            {
                accepted.Add(path);
            }
        }

        return accepted;
    }

    private static bool IsImportable(string path)
    {
        try
        {
            // Every folder is accepted as it is: the importer walks it and reports when it found no
            // supported file at all, which is a better answer than rejecting the drop silently.
            return Directory.Exists(path)
                || (File.Exists(path) && MediaFormats.GetKind(path) is not null);
        }
        catch (Exception exception) when (exception is ArgumentException
            or IOException
            or NotSupportedException
            or UnauthorizedAccessException
            or System.Security.SecurityException)
        {
            // A malformed drag payload must not break the drag operation.
            return false;
        }
    }
}
