using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// Presentation rules shared by every folder tree of the app: sibling folders are listed by name in
/// natural order, and trees open collapsed except for the path to the current selection. Only the
/// top-level folders of the main window can follow the manual order recorded with "置顶"; every
/// deeper level — and every dialog tree — stays in name order. Keeping the rules here guarantees
/// that the tree of the main window and the trees of dialogs (such as "移动到") look alike.
/// </summary>
internal static class FolderTreeRules
{
    /// <summary>
    /// Sibling folders are always listed by name using the same natural order as Windows Explorer
    /// ("2月" before "10月").
    /// </summary>
    public static IEnumerable<FolderNodeViewModel> OrderByName(IEnumerable<FolderNodeViewModel> nodes) =>
        nodes.OrderBy(node => node.Label, NaturalStringComparer.Instance);

    /// <summary>
    /// True for a folder directly below the library root. Only those can be pinned; deeper folders
    /// always follow the name order.
    /// </summary>
    public static bool IsTopLevelLibraryFolder(FolderNodeViewModel node) =>
        node is { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 }
        && !node.Folder.Contains('\\');

    /// <summary>
    /// Orders the top-level library folders. In manual mode the recorded folders come first in their
    /// recorded order and folders without a recorded position follow by name; in name mode every
    /// folder is sorted by name. Subfolders are never affected.
    /// </summary>
    public static IEnumerable<FolderNodeViewModel> OrderTopLevel(
        IEnumerable<FolderNodeViewModel> nodes,
        FolderSortMode mode,
        IReadOnlyList<string>? manualOrder)
    {
        ArgumentNullException.ThrowIfNull(nodes);

        if (mode != FolderSortMode.Manual || manualOrder is not { Count: > 0 })
        {
            return OrderByName(nodes);
        }

        var positions = CreatePositions(manualOrder);

        return nodes
            .OrderBy(node => PositionOf(node, positions))
            .ThenBy(node => node.Label, NaturalStringComparer.Instance);
    }

    /// <summary>
    /// Moves <paramref name="folder"/> to the front of <paramref name="order"/> and keeps the
    /// relative order of every other folder; folders missing from the list are appended at the end.
    /// </summary>
    public static IReadOnlyList<string> PinFirst(IReadOnlyList<string> order, string folder)
    {
        ArgumentNullException.ThrowIfNull(order);
        ArgumentException.ThrowIfNullOrWhiteSpace(folder);

        var remaining = order.Where(entry => !string.Equals(entry, folder, StringComparison.OrdinalIgnoreCase));

        return [folder, .. remaining];
    }

    /// <summary>Replaces an entry of the recorded order, keeping its position.</summary>
    public static IReadOnlyList<string> RenameInOrder(
        IReadOnlyList<string> order,
        string folder,
        string renamedFolder)
    {
        ArgumentNullException.ThrowIfNull(order);
        ArgumentException.ThrowIfNullOrWhiteSpace(folder);
        ArgumentException.ThrowIfNullOrWhiteSpace(renamedFolder);

        return order
            .Select(entry => string.Equals(entry, folder, StringComparison.OrdinalIgnoreCase)
                ? renamedFolder
                : entry)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();
    }

    /// <summary>Drops a folder from the recorded order; other positions are kept.</summary>
    public static IReadOnlyList<string> RemoveFromOrder(IReadOnlyList<string> order, string folder)
    {
        ArgumentNullException.ThrowIfNull(order);
        ArgumentException.ThrowIfNullOrWhiteSpace(folder);

        return order
            .Where(entry => !string.Equals(entry, folder, StringComparison.OrdinalIgnoreCase))
            .ToList();
    }

    private static Dictionary<string, int> CreatePositions(IReadOnlyList<string> manualOrder)
    {
        var positions = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        for (var index = 0; index < manualOrder.Count; index++)
        {
            var folder = (manualOrder[index] ?? string.Empty).Trim();

            if (folder.Length > 0)
            {
                positions.TryAdd(folder, index);
            }
        }

        return positions;
    }

    private static int PositionOf(FolderNodeViewModel node, Dictionary<string, int> positions) =>
        node.Folder is { Length: > 0 } folder && positions.TryGetValue(folder, out var position)
            ? position
            : int.MaxValue;

    /// <summary>Puts the children of <paramref name="parent"/> in name order.</summary>
    public static void SortChildren(FolderNodeViewModel parent)
    {
        ArgumentNullException.ThrowIfNull(parent);

        if (parent.Children.Count < 2)
        {
            return;
        }

        var sorted = OrderByName(parent.Children).ToList();

        parent.Children.Clear();

        foreach (var child in sorted)
        {
            parent.Children.Add(child);
        }
    }

    /// <summary>Puts every sibling group of the trees in name order.</summary>
    public static void SortAllChildren(IEnumerable<FolderNodeViewModel> roots)
    {
        foreach (var node in Enumerate(roots))
        {
            SortChildren(node);
        }
    }

    /// <summary>Opens every ancestor of <paramref name="target"/> so that the node is visible.</summary>
    public static bool ExpandAncestors(IEnumerable<FolderNodeViewModel> roots, FolderNodeViewModel target) =>
        ExpandAncestorsCore(roots, target);

    /// <summary>Walks the trees depth first, parents before their children.</summary>
    public static IEnumerable<FolderNodeViewModel> Enumerate(IEnumerable<FolderNodeViewModel> nodes)
    {
        foreach (var node in nodes)
        {
            yield return node;

            foreach (var child in Enumerate(node.Children))
            {
                yield return child;
            }
        }
    }

    private static bool ExpandAncestorsCore(IEnumerable<FolderNodeViewModel> nodes, FolderNodeViewModel target)
    {
        foreach (var node in nodes)
        {
            if (ReferenceEquals(node, target))
            {
                return true;
            }

            if (node.Children.Count > 0 && ExpandAncestorsCore(node.Children, target))
            {
                node.IsExpanded = true;
                return true;
            }
        }

        return false;
    }
}
