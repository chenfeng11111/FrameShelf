using System.Collections.ObjectModel;
using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 当前资源库的文件夹树。资源库文件夹以相对层级展示，外部引用的媒体则按绝对文件夹路径归集到
/// 「外部引用」节点之下。
/// </summary>
public partial class FolderTreeViewModel : ObservableObject
{
    private Action<MediaLocationKind?, string?>? _onFolderSelected;
    private bool _suppressSelectionCallback;
    private FolderNodeViewModel? _rootNode;

    /// <summary>创建按名称顺序排列的树，不带已记录的手动顺序。</summary>
    public FolderTreeViewModel() => _selectedSortOption = SortOptions[0];

    /// <summary>顶层节点；始终以「全部媒体」节点开头。</summary>
    public ObservableCollection<FolderNodeViewModel> Roots { get; } = [];

    /// <summary>文件夹树工具栏提供的排序模式。</summary>
    public IReadOnlyList<FolderSortOption> SortOptions { get; } =
    [
        new(FolderSortMode.Name, "按名称排序"),
        new(FolderSortMode.Manual, "手动排序")
    ];

    /// <summary>
    /// 已记录的顶层资源库文件夹手动顺序，最前面的文件夹排在最前。显示名称顺序期间该顺序仍会
    /// 保留，因此切换回来时可以恢复。
    /// </summary>
    public IReadOnlyList<string> ManualOrder { get; private set; } = [];

    /// <summary>顶层文件夹的排序方式；子文件夹始终遵循名称顺序。</summary>
    public FolderSortMode SortMode => SelectedSortOption.Mode;

    /// <summary>按显示顺序排列的顶层资源库文件夹。</summary>
    public IReadOnlyList<string> TopLevelFolders => CurrentTopLevelOrder();

    [ObservableProperty]
    private FolderSortOption _selectedSortOption;

    [ObservableProperty]
    private FolderNodeViewModel? _selectedNode;

    /// <summary>文件夹树正在展示文件夹时为 true；未打开资源库时为 false。</summary>
    [ObservableProperty]
    private bool _hasFolders;

    /// <summary>资源库中媒体的总数。</summary>
    public int TotalCount { get; private set; }

    public MediaLocationKind? SelectedKind => SelectedNode?.LocationKind;

    public string? SelectedFolder => SelectedNode?.Folder;

    /// <summary>
    /// 当文件夹是从树外部被选中、且视图应滚动到该文件夹时触发——例如定位某个位于深层文件夹中的
    /// 文件的媒体。视图不能简单地跟随 <see cref="SelectedNode"/>：用指针选择文件夹时必须让树
    /// 保持原位。
    /// </summary>
    public event Action<FolderNodeViewModel>? RevealRequested;

    /// <summary>把树与浏览区连接起来。</summary>
    public void Initialize(Action<MediaLocationKind?, string?> onFolderSelected)
    {
        _onFolderSelected = onFolderSelected ?? throw new ArgumentNullException(nameof(onFolderSelected));
    }

    /// <summary>
    /// 应用资源库中记录的排序。在打开资源库时、加载树之前调用，使首次加载就显示手动顺序。
    /// </summary>
    public void RestoreOrder(FolderOrderState state)
    {
        ArgumentNullException.ThrowIfNull(state);

        ManualOrder = state.Folders?.ToArray() ?? [];

        // 赋值该选项会为工具栏触发 PropertyChanged；已显示节点的重新排序在
        // OnSelectedSortOptionChanged 中完成。
        SelectedSortOption = SortOptions.First(option => option.Mode == state.Mode);
    }

    /// <summary>
    /// 切换顶层文件夹的排序方式，并立即重排可见的树。选择名称顺序时，已记录的手动顺序仍会
    /// 保留。
    /// </summary>
    public void SetSortMode(FolderSortMode mode)
    {
        var option = SortOptions.First(candidate => candidate.Mode == mode);

        if (!ReferenceEquals(SelectedSortOption, option))
        {
            SelectedSortOption = option;
            return;
        }

        ReorderTopLevel();
    }

    /// <summary>
    /// 把一个顶层文件夹移到树的最高处，其他文件夹保持当前顺序，并切换到手动顺序以让结果可见。
    /// 返回记录后的顺序。
    /// </summary>
    public IReadOnlyList<string> PinToTop(string folder)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(folder);

        ManualOrder = FolderTreeRules.PinFirst(CurrentTopLevelOrder(), folder);

        if (SelectedSortOption.Mode == FolderSortMode.Manual)
        {
            ReorderTopLevel();
        }
        else
        {
            // 置顶是手动操作，此后再显示名称顺序会掩盖其结果。
            SetSortMode(FolderSortMode.Manual);
        }

        return ManualOrder;
    }

    /// <summary>
    /// 顶层文件夹在磁盘上重命名后，保留其在顺序中的位置。树本身由调用方重新加载，按新的文件夹
    /// 名称重建节点。
    /// </summary>
    public void RenameInManualOrder(string folder, string renamedFolder)
    {
        if (!IsRecorded(folder))
        {
            return;
        }

        ManualOrder = FolderTreeRules.RenameInOrder(ManualOrder, folder, renamedFolder);
    }

    /// <summary>忘记一个已从资源库中删除的顶层文件夹。</summary>
    public void RemoveFromManualOrder(string folder)
    {
        if (!IsRecorded(folder))
        {
            return;
        }

        ManualOrder = FolderTreeRules.RemoveFromOrder(ManualOrder, folder);
    }

    /// <summary>
    /// 根据存储中的文件夹计数和磁盘上找到的文件夹重建树，并恢复之前的选中项。
    /// <paramref name="physicalFolders"/> 列出资源库文件夹内的所有文件夹，因此没有媒体的文件夹
    /// 也会显示。
    /// </summary>
    public void Load(IReadOnlyList<FolderEntry> folders, int totalCount, IReadOnlyList<string>? physicalFolders = null)
    {
        ArgumentNullException.ThrowIfNull(folders);

        var previousKind = SelectedNode?.LocationKind;
        var previousFolder = SelectedNode?.Folder;
        var hadSelection = SelectedNode is not null;
        var expandedNodes = FolderTreeRules.Enumerate(Roots)
            .Where(node => node.IsExpanded)
            .Select(node => (node.LocationKind, node.Folder))
            .ToHashSet();

        TotalCount = totalCount;

        _suppressSelectionCallback = true;

        try
        {
            Roots.Clear();

            _rootNode = new FolderNodeViewModel(
                "全部媒体",
                null,
                null,
                totalCount,
                isRoot: true,
                OnNodeSelected);

            Roots.Add(_rootNode);

            var libraryFolders = folders
                .Where(entry => entry.LocationKind == MediaLocationKind.Library && entry.Folder.Length > 0)
                .ToList();

            var referencedFolders = folders
                .Where(entry => entry.LocationKind == MediaLocationKind.Referenced)
                .ToList();

            AddLibraryNodes(libraryFolders, physicalFolders);
            AddReferencedNodes(referencedFolders);

            // 对每一组同级节点排序，包括并非由 CreateNodes 构建的「外部引用」顶层文件夹。
            // Roots 自身的顺序保持「全部媒体」在最前、「外部引用」在最后。
            FolderTreeRules.SortAllChildren(Roots);

            // 文件夹默认折叠；只有重新加载前用户已展开过的节点会再次展开。通往选中项的路径在
            // 下方展开。
            foreach (var node in FolderTreeRules.Enumerate(Roots).Where(node => node.Children.Count > 0))
            {
                if (expandedNodes.Contains((node.LocationKind, node.Folder)))
                {
                    node.IsExpanded = true;
                }
            }

            FolderNodeViewModel selected;

            if (hadSelection || previousKind is not null || previousFolder is not null)
            {
                selected = FindNode(previousKind, previousFolder) ?? _rootNode;
            }
            else
            {
                selected = _rootNode;
            }

            SelectedNode = selected;
            selected.IsSelected = true;
            FolderTreeRules.ExpandAncestors(Roots, selected);
            HasFolders = Roots.Count > 0;
        }
        finally
        {
            _suppressSelectionCallback = false;
        }
    }

    /// <summary>未打开资源库时清空树。</summary>
    public void Reset()
    {
        _suppressSelectionCallback = true;

        try
        {
            Roots.Clear();
            SelectedNode = null;
            _rootNode = null;
            TotalCount = 0;
            HasFolders = false;
            ManualOrder = [];
            SelectedSortOption = SortOptions[0];
        }
        finally
        {
            _suppressSelectionCallback = false;
        }
    }

    /// <summary>选中「全部媒体」节点，且不改变浏览区筛选。</summary>
    public void SelectRoot(bool notify = false)
    {
        if (_rootNode is null)
        {
            return;
        }

        SelectNode(_rootNode, notify);
    }

    /// <summary>
    /// 选中某个资源库文件夹的节点；文件夹已不存在时选中根节点。
    /// </summary>
    public void SelectLibraryFolder(string folder, bool notify = true) =>
        SelectFolder(MediaLocationKind.Library, folder, notify);

    /// <summary>
    /// 选中展示某个文件夹的节点，其中 <paramref name="locationKind"/> 为 null 时选中「全部媒体」。
    /// 用于需要在浏览区中显示某个媒体项的场景。传入 <paramref name="reveal"/> 时还会请求视图
    /// 滚动到该节点。
    /// </summary>
    public void SelectFolder(
        MediaLocationKind? locationKind,
        string? folder,
        bool notify = true,
        bool reveal = false) =>
        SelectNode(FindNode(locationKind, folder) ?? _rootNode!, notify, reveal);

    private void SelectNode(FolderNodeViewModel node, bool notify, bool reveal = false)
    {
        _suppressSelectionCallback = true;

        try
        {
            foreach (var candidate in FolderTreeRules.Enumerate(Roots))
            {
                candidate.IsSelected = false;
            }

            SelectedNode = node;
            node.IsSelected = true;
            FolderTreeRules.ExpandAncestors(Roots, node);
        }
        finally
        {
            _suppressSelectionCallback = false;
        }

        if (reveal)
        {
            RevealRequested?.Invoke(node);
        }

        if (notify)
        {
            _onFolderSelected?.Invoke(node.LocationKind, node.Folder);
        }
    }

    private void OnNodeSelected(FolderNodeViewModel node)
    {
        if (_suppressSelectionCallback)
        {
            return;
        }

        SelectedNode = node;
        _onFolderSelected?.Invoke(node.LocationKind, node.Folder);
    }

    private void AddLibraryNodes(IReadOnlyList<FolderEntry> entries, IReadOnlyList<string>? physicalFolders)
    {
        // 文件夹的计数只包含直接存放在其中的媒体；子文件夹单独计数，并且只在展开时显示。
        var counts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        foreach (var entry in entries)
        {
            var folder = NormalizePath(entry.Folder);
            counts[folder] = counts.GetValueOrDefault(folder) + entry.Count;
        }

        // 每个祖先节点也会显示；如果它只在子文件夹中存放媒体，则计数为零。
        foreach (var folder in counts.Keys.ToList())
        {
            AddAncestors(counts, folder);
        }

        if (physicalFolders is not null)
        {
            // 没有媒体的文件夹没有对应条目，以计数零显示。
            foreach (var folder in physicalFolders)
            {
                AddAncestors(counts, folder);
            }
        }

        if (counts.Count == 0)
        {
            return;
        }

        var nodes = CreateNodes(counts, path => path.Split('\\')[^1], MediaLocationKind.Library);

        foreach (var node in FolderTreeRules.OrderTopLevel(
                     nodes.Where(node => node.ParentPath is null).Select(node => node.Node),
                     SortMode,
                     ManualOrder))
        {
            Roots.Add(node);
        }
    }

    private void AddReferencedNodes(IReadOnlyList<FolderEntry> entries)
    {
        if (entries.Count == 0)
        {
            return;
        }

        // 外部引用文件夹的计数方式与资源库文件夹完全一致。「外部引用」节点本身保留所有外部引用
        // 媒体的总数，以便选中它时仍能看到全部内容。
        var counts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        foreach (var entry in entries)
        {
            var folder = NormalizePath(entry.Folder);
            counts[folder] = counts.GetValueOrDefault(folder) + entry.Count;
        }

        foreach (var folder in counts.Keys.ToList())
        {
            AddAncestors(counts, folder);
        }

        var total = entries.Sum(entry => entry.Count);
        var externalRoot = new FolderNodeViewModel(
            "外部引用",
            MediaLocationKind.Referenced,
            null,
            total,
            onSelected: OnNodeSelected);

        var nodes = CreateNodes(
            counts,
            path => path.Split('\\')[^1],
            MediaLocationKind.Referenced);

        foreach (var node in nodes.Where(node => node.ParentPath is null))
        {
            externalRoot.Children.Add(node.Node);
        }

        Roots.Add(externalRoot);
    }

    private static void AddAncestors(Dictionary<string, int> counts, string folder)
    {
        foreach (var ancestor in GetRelativeAncestors(folder))
        {
            counts.TryAdd(ancestor, 0);
        }
    }

    private List<(string? ParentPath, FolderNodeViewModel Node)> CreateNodes(
        Dictionary<string, int> counts,
        Func<string, string> labelSelector,
        MediaLocationKind locationKind)
    {
        var result = new List<(string?, FolderNodeViewModel)>(counts.Count);
        var created = new Dictionary<string, FolderNodeViewModel>(StringComparer.OrdinalIgnoreCase);

        foreach (var path in counts.Keys.OrderBy(path => path, StringComparer.OrdinalIgnoreCase))
        {
            created[path] = new FolderNodeViewModel(
                labelSelector(path),
                locationKind,
                path,
                counts[path],
                onSelected: OnNodeSelected);
        }

        foreach (var pair in created)
        {
            var parentPath = GetParentPath(pair.Key);

            if (parentPath is not null && created.TryGetValue(parentPath, out var parent))
            {
                parent.Children.Add(pair.Value);
            }

            result.Add((parentPath, pair.Value));
        }

        foreach (var parent in created.Values)
        {
            FolderTreeRules.SortChildren(parent);
        }

        return result;
    }

    private static string? GetParentPath(string path)
    {
        var separatorIndex = path.LastIndexOf('\\');

        if (separatorIndex <= 0)
        {
            return null;
        }

        var parent = path[..separatorIndex];

        return parent.Length == 0 ? null : parent;
    }

    private static IEnumerable<string> GetRelativeAncestors(string folder)
    {
        var segments = NormalizePath(folder).Split('\\', StringSplitOptions.RemoveEmptyEntries);

        for (var length = 1; length <= segments.Length; length++)
        {
            yield return string.Join('\\', segments.Take(length));
        }
    }

    private static string NormalizePath(string path) =>
        path.Replace(Path.AltDirectorySeparatorChar, Path.DirectorySeparatorChar)
            .TrimEnd(Path.DirectorySeparatorChar);

    private FolderNodeViewModel? FindNode(MediaLocationKind? locationKind, string? folder)
    {
        return FolderTreeRules.Enumerate(Roots).FirstOrDefault(node =>
            node.LocationKind == locationKind
            && string.Equals(node.Folder, folder, StringComparison.OrdinalIgnoreCase));
    }

    partial void OnSelectedSortOptionChanged(FolderSortOption value) => ReorderTopLevel();

    /// <summary>当前显示在顶层的文件夹，按显示顺序排列。</summary>
    private List<string> CurrentTopLevelOrder() =>
        Roots.Where(FolderTreeRules.IsTopLevelLibraryFolder)
            .Select(node => node.Folder!)
            .ToList();

    /// <summary>
    /// 在不重建节点的前提下重排已显示的顶层文件夹，使其展开状态和选中状态得以保留。只有顶层节点
    /// 的位置会变化；「全部媒体」保持在最前，「外部引用」保持在最后。
    /// </summary>
    private void ReorderTopLevel()
    {
        var topLevel = Roots.Where(FolderTreeRules.IsTopLevelLibraryFolder).ToList();

        if (topLevel.Count < 2)
        {
            return;
        }

        var ordered = FolderTreeRules.OrderTopLevel(topLevel, SortMode, ManualOrder).ToList();

        if (topLevel.SequenceEqual(ordered))
        {
            return;
        }

        var selected = SelectedNode;
        var expanded = FolderTreeRules.Enumerate(Roots).Where(node => node.IsExpanded).ToList();
        var suppressCallback = _suppressSelectionCallback;
        _suppressSelectionCallback = true;

        try
        {
            var index = 0;

            for (var position = 0; position < Roots.Count; position++)
            {
                if (FolderTreeRules.IsTopLevelLibraryFolder(Roots[position]))
                {
                    Roots[position] = ordered[index++];
                }
            }

            // 替换条目会重建其容器，从而清除树的展开状态和选中状态；两者都会恢复，让用户仍停留
            // 在同一个文件夹上。
            foreach (var node in expanded)
            {
                node.IsExpanded = true;
            }

            if (selected is not null)
            {
                SelectedNode = selected;
                selected.IsSelected = true;
            }
        }
        finally
        {
            _suppressSelectionCallback = suppressCallback;
        }
    }

    private bool IsRecorded(string folder) =>
        ManualOrder.Any(entry => string.Equals(entry, folder, StringComparison.OrdinalIgnoreCase));
}
