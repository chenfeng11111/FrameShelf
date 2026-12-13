using System.Collections.ObjectModel;
using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The folder tree of the current library. Library folders are shown as a relative hierarchy and
/// referenced media is grouped below an "外部引用" node using the absolute folder paths.
/// </summary>
public partial class FolderTreeViewModel : ObservableObject
{
    private Action<MediaLocationKind?, string?>? _onFolderSelected;
    private bool _suppressSelectionCallback;
    private FolderNodeViewModel? _rootNode;

    /// <summary>Creates the tree in name order without a recorded manual order.</summary>
    public FolderTreeViewModel() => _selectedSortOption = SortOptions[0];

    /// <summary>Top-level nodes; always starts with the "全部媒体" node.</summary>
    public ObservableCollection<FolderNodeViewModel> Roots { get; } = [];

    /// <summary>The order modes offered by the folder tree toolbar.</summary>
    public IReadOnlyList<FolderSortOption> SortOptions { get; } =
    [
        new(FolderSortMode.Name, "按名称排序"),
        new(FolderSortMode.Manual, "手动排序")
    ];

    /// <summary>
    /// The recorded manual order of the top-level library folders, first folder first. It is kept
    /// while the name order is shown, so switching back restores it.
    /// </summary>
    public IReadOnlyList<string> ManualOrder { get; private set; } = [];

    /// <summary>How the top-level folders are ordered; subfolders always follow the name order.</summary>
    public FolderSortMode SortMode => SelectedSortOption.Mode;

    /// <summary>The top-level library folders in display order.</summary>
    public IReadOnlyList<string> TopLevelFolders => CurrentTopLevelOrder();

    [ObservableProperty]
    private FolderSortOption _selectedSortOption;

    [ObservableProperty]
    private FolderNodeViewModel? _selectedNode;

    /// <summary>True while the tree shows folders; false when no library is open.</summary>
    [ObservableProperty]
    private bool _hasFolders;

    /// <summary>Total number of media items in the library.</summary>
    public int TotalCount { get; private set; }

    public MediaLocationKind? SelectedKind => SelectedNode?.LocationKind;

    public string? SelectedFolder => SelectedNode?.Folder;

    /// <summary>
    /// Raised when a folder was selected from outside the tree and the view should scroll to it — the
    /// media of a file that lives in a deep folder, for example. The view cannot simply follow
    /// <see cref="SelectedNode"/>: choosing a folder with the pointer has to leave the tree where it is.
    /// </summary>
    public event Action<FolderNodeViewModel>? RevealRequested;

    /// <summary>Connects the tree to the browser.</summary>
    public void Initialize(Action<MediaLocationKind?, string?> onFolderSelected)
    {
        _onFolderSelected = onFolderSelected ?? throw new ArgumentNullException(nameof(onFolderSelected));
    }

    /// <summary>
    /// Applies the order recorded in the library. Called when a library is opened, before the tree is
    /// loaded, so that the first load already shows the manual order.
    /// </summary>
    public void RestoreOrder(FolderOrderState state)
    {
        ArgumentNullException.ThrowIfNull(state);

        ManualOrder = state.Folders?.ToArray() ?? [];

        // Assigning the option raises PropertyChanged for the toolbar; the reorder of the nodes that
        // are already shown happens in OnSelectedSortOptionChanged.
        SelectedSortOption = SortOptions.First(option => option.Mode == state.Mode);
    }

    /// <summary>
    /// Switches the order of the top-level folders and reorders the visible tree at once. The
    /// recorded manual order is kept when the name order is chosen.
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
    /// Moves a top-level folder to the very top of the tree, keeps every other folder in its current
    /// order, and shows the manual order so the result is visible. Returns the recorded order.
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
            // Pinning is a manual gesture; showing the name order afterwards would hide its result.
            SetSortMode(FolderSortMode.Manual);
        }

        return ManualOrder;
    }

    /// <summary>
    /// Keeps the position of a top-level folder after it was renamed on disk. The tree itself is
    /// reloaded by the caller, which builds the nodes from the new folder names.
    /// </summary>
    public void RenameInManualOrder(string folder, string renamedFolder)
    {
        if (!IsRecorded(folder))
        {
            return;
        }

        ManualOrder = FolderTreeRules.RenameInOrder(ManualOrder, folder, renamedFolder);
    }

    /// <summary>Forgets a top-level folder that was deleted from the library.</summary>
    public void RemoveFromManualOrder(string folder)
    {
        if (!IsRecorded(folder))
        {
            return;
        }

        ManualOrder = FolderTreeRules.RemoveFromOrder(ManualOrder, folder);
    }

    /// <summary>
    /// Rebuilds the tree from the store folder counts and the folders found on disk, and restores
    /// the previous selection. <paramref name="physicalFolders"/> lists every folder inside the
    /// library folder, so folders without media are shown as well.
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

            // Sort every sibling group, including the top-level folders of "外部引用" that are not
            // built by CreateNodes. The order of Roots itself keeps "全部媒体" first and
            // "外部引用" last.
            FolderTreeRules.SortAllChildren(Roots);

            // Folders are collapsed by default; only nodes the user had opened before the reload
            // are expanded again. The path to the selection is opened below.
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

    /// <summary>Clears the tree when no library is open.</summary>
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

    /// <summary>Selects the "全部媒体" node without changing the browser filter.</summary>
    public void SelectRoot(bool notify = false)
    {
        if (_rootNode is null)
        {
            return;
        }

        SelectNode(_rootNode, notify);
    }

    /// <summary>
    /// Selects the node of a library folder, or the root when the folder no longer exists.
    /// </summary>
    public void SelectLibraryFolder(string folder, bool notify = true) =>
        SelectFolder(MediaLocationKind.Library, folder, notify);

    /// <summary>
    /// Selects the node that shows a folder, where a null <paramref name="locationKind"/> selects
    /// "全部媒体". Used when a media item has to be shown in the browser. With
    /// <paramref name="reveal"/> the view is asked to scroll the node into view as well.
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
        // A folder's count covers the media stored directly inside it; subfolders are counted
        // separately and only appear when expanded.
        var counts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        foreach (var entry in entries)
        {
            var folder = NormalizePath(entry.Folder);
            counts[folder] = counts.GetValueOrDefault(folder) + entry.Count;
        }

        // Every ancestor is shown as well, with a count of zero when it only holds media in
        // subfolders.
        foreach (var folder in counts.Keys.ToList())
        {
            AddAncestors(counts, folder);
        }

        if (physicalFolders is not null)
        {
            // Folders without media have no entries; they are shown with a count of zero.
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

        // Referenced folders are counted exactly like library folders. The "外部引用" node itself
        // keeps the total of all referenced media so that selecting it still shows everything.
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

    /// <summary>The folders currently shown at the top level, in display order.</summary>
    private List<string> CurrentTopLevelOrder() =>
        Roots.Where(FolderTreeRules.IsTopLevelLibraryFolder)
            .Select(node => node.Folder!)
            .ToList();

    /// <summary>
    /// Reorders the top-level folders that are already shown without rebuilding the nodes, so their
    /// expansion and selection survive. Only the positions of the top-level nodes change; "全部媒体"
    /// stays first and "外部引用" stays last.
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

            // Replacing an item recreates its container, which clears the expansion and selection the
            // tree had; both are put back so the user keeps looking at the same folder.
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
