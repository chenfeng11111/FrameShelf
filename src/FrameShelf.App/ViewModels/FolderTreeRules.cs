using FrameShelf.App.Helpers;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// Presentation rules shared by every folder tree of the app: sibling folders are always listed by
/// name in natural order, and trees open collapsed except for the path to the current selection.
/// Keeping the rules here guarantees that the tree of the main window and the trees of dialogs
/// (such as "移动到") look and behave the same.
/// </summary>
internal static class FolderTreeRules
{
    /// <summary>
    /// Sibling folders are always listed by name using the same natural order as Windows Explorer
    /// ("2月" before "10月").
    /// </summary>
    public static IEnumerable<FolderNodeViewModel> OrderByName(IEnumerable<FolderNodeViewModel> nodes) =>
        nodes.OrderBy(node => node.Label, NaturalStringComparer.Instance);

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
