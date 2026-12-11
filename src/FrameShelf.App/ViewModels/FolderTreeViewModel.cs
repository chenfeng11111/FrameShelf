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

    /// <summary>Top-level nodes; always starts with the "全部媒体" node.</summary>
    public ObservableCollection<FolderNodeViewModel> Roots { get; } = [];

    [ObservableProperty]
    private FolderNodeViewModel? _selectedNode;

    /// <summary>Total number of media items in the library.</summary>
    public int TotalCount { get; private set; }

    public MediaLocationKind? SelectedKind => SelectedNode?.LocationKind;

    public string? SelectedFolder => SelectedNode?.Folder;

    /// <summary>Connects the tree to the browser.</summary>
    public void Initialize(Action<MediaLocationKind?, string?> onFolderSelected)
    {
        _onFolderSelected = onFolderSelected ?? throw new ArgumentNullException(nameof(onFolderSelected));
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

            foreach (var node in EnumerateNodes(Roots).Where(node => node.Children.Count > 0))
            {
                // The referenced hierarchy starts at an absolute path (for example "C:\Users\..."),
                // so only "外部引用" is expanded; its drive chain is expanded on demand.
                node.IsExpanded = node.LocationKind != MediaLocationKind.Referenced || node.Folder is null;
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
        SelectNode(FindNode(MediaLocationKind.Library, folder) ?? _rootNode!, notify);

    private void SelectNode(FolderNodeViewModel node, bool notify)
    {
        _suppressSelectionCallback = true;

        try
        {
            foreach (var candidate in EnumerateNodes(Roots))
            {
                candidate.IsSelected = false;
            }

            SelectedNode = node;
            node.IsSelected = true;
        }
        finally
        {
            _suppressSelectionCallback = false;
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
        var counts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        foreach (var entry in entries)
        {
            foreach (var ancestor in GetRelativeAncestors(entry.Folder))
            {
                counts[ancestor] = counts.GetValueOrDefault(ancestor) + entry.Count;
            }
        }

        if (physicalFolders is not null)
        {
            // Folders without media have no entries; they are shown with a count of zero.
            foreach (var folder in physicalFolders)
            {
                foreach (var ancestor in GetRelativeAncestors(folder))
                {
                    counts.TryAdd(ancestor, 0);
                }
            }
        }

        if (counts.Count == 0)
        {
            return;
        }

        var nodes = CreateNodes(counts, path => path.Split('\\')[^1], MediaLocationKind.Library);

        foreach (var node in nodes.Where(node => node.ParentPath is null))
        {
            Roots.Add(node.Node);
        }
    }

    private void AddReferencedNodes(IReadOnlyList<FolderEntry> entries)
    {
        if (entries.Count == 0)
        {
            return;
        }

        var counts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        foreach (var entry in entries)
        {
            var normalized = NormalizePath(entry.Folder);
            var segments = normalized.Split('\\', StringSplitOptions.RemoveEmptyEntries);

            for (var length = 1; length <= segments.Length; length++)
            {
                var ancestor = string.Join('\\', segments.Take(length));
                counts[ancestor] = counts.GetValueOrDefault(ancestor) + entry.Count;
            }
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

        if (externalRoot.Children.Count > 0)
        {
            externalRoot.IsExpanded = true;
        }

        Roots.Add(externalRoot);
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
            SortChildren(parent);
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

    private static void SortChildren(FolderNodeViewModel parent)
    {
        if (parent.Children.Count < 2)
        {
            return;
        }

        var sorted = parent.Children
            .OrderBy(child => child.Label, StringComparer.CurrentCultureIgnoreCase)
            .ToList();

        parent.Children.Clear();

        foreach (var child in sorted)
        {
            parent.Children.Add(child);
        }
    }

    private FolderNodeViewModel? FindNode(MediaLocationKind? locationKind, string? folder)
    {
        return EnumerateNodes(Roots).FirstOrDefault(node =>
            node.LocationKind == locationKind
            && string.Equals(node.Folder, folder, StringComparison.OrdinalIgnoreCase));
    }

    private static IEnumerable<FolderNodeViewModel> EnumerateNodes(IEnumerable<FolderNodeViewModel> nodes)
    {
        foreach (var node in nodes)
        {
            yield return node;

            foreach (var child in EnumerateNodes(node.Children))
            {
                yield return child;
            }
        }
    }
}
