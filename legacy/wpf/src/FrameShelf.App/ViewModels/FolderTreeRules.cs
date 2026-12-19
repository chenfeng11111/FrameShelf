using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 应用内所有文件夹树共用的展示规则：同级文件夹按名称以自然排序列出，树默认全部折叠，只展开
/// 通往当前选中项的路径。只有主窗口的顶层文件夹可以遵循通过「置顶」记录的手动顺序；更深的
/// 层级以及每个弹窗中的树都保持名称顺序。把规则集中在此处，可保证主窗口的文件夹树与弹窗
/// （例如「移动到」）中的文件夹树外观一致。
/// </summary>
internal static class FolderTreeRules
{
    /// <summary>
    /// 同级文件夹始终按名称排列，使用与 Windows 资源管理器相同的自然排序
    /// （「2月」排在「10月」之前）。
    /// </summary>
    public static IEnumerable<FolderNodeViewModel> OrderByName(IEnumerable<FolderNodeViewModel> nodes) =>
        nodes.OrderBy(node => node.Label, NaturalStringComparer.Instance);

    /// <summary>
    /// 当文件夹直接位于资源库根目录之下时为 true。只有这些文件夹可以置顶；更深层级的文件夹
    /// 始终遵循名称顺序。
    /// </summary>
    public static bool IsTopLevelLibraryFolder(FolderNodeViewModel node) =>
        node is { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 }
        && !node.Folder.Contains('\\');

    /// <summary>
    /// 对顶层资源库文件夹排序。手动模式下，已记录的文件夹按记录顺序排在最前，没有记录位置的
    /// 文件夹按名称排在后面；名称模式下所有文件夹都按名称排序。子文件夹不受影响。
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
    /// 把 <paramref name="folder"/> 移到 <paramref name="order"/> 的最前面，并保持其他所有文件夹的
    /// 相对顺序；列表中缺失的文件夹会补到末尾。
    /// </summary>
    public static IReadOnlyList<string> PinFirst(IReadOnlyList<string> order, string folder)
    {
        ArgumentNullException.ThrowIfNull(order);
        ArgumentException.ThrowIfNullOrWhiteSpace(folder);

        var remaining = order.Where(entry => !string.Equals(entry, folder, StringComparison.OrdinalIgnoreCase));

        return [folder, .. remaining];
    }

    /// <summary>替换已记录顺序中的某一项，并保持其位置不变。</summary>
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

    /// <summary>从已记录顺序中移除一个文件夹；其他文件夹的位置保持不变。</summary>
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

    /// <summary>把 <paramref name="parent"/> 的子节点按名称排序。</summary>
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

    /// <summary>把树中每一组同级节点都按名称排序。</summary>
    public static void SortAllChildren(IEnumerable<FolderNodeViewModel> roots)
    {
        foreach (var node in Enumerate(roots))
        {
            SortChildren(node);
        }
    }

    /// <summary>展开 <paramref name="target"/> 的所有祖先节点，使该节点可见。</summary>
    public static bool ExpandAncestors(IEnumerable<FolderNodeViewModel> roots, FolderNodeViewModel target) =>
        ExpandAncestorsCore(roots, target);

    /// <summary>按深度优先遍历树，父节点先于其子节点。</summary>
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
