using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// State of the "move to" dialog: the library folders as a tree whose first node is the library root.
/// The tree follows the presentation rules of the folder tree of the main window: sibling folders are
/// sorted by name and the tree opens collapsed down to the folder that holds the files being moved, so
/// that the user starts where those files are instead of at the top of the library. The manual order
/// that "置顶" records for the top-level folders of the main window does not apply here, so a folder is
/// always found at the same place in this picker.
/// </summary>
public sealed partial class MoveToDialogViewModel : ObservableObject
{
    /// <summary>Creates the dialog state and preselects <paramref name="initialFolder"/> when it exists.</summary>
    public MoveToDialogViewModel(IReadOnlyList<string> folders, string? initialFolder)
    {
        ArgumentNullException.ThrowIfNull(folders);

        var root = new FolderNodeViewModel(
            "资源库根目录",
            MediaLocationKind.Library,
            null,
            0,
            isRoot: true,
            onSelected: OnNodeSelected);

        Roots.Add(root);

        var nodes = new Dictionary<string, FolderNodeViewModel>(StringComparer.OrdinalIgnoreCase);

        foreach (var folder in folders)
        {
            var segments = folder.Split('\\', StringSplitOptions.RemoveEmptyEntries);
            var parent = root;
            var currentPath = string.Empty;

            foreach (var segment in segments)
            {
                currentPath = currentPath.Length == 0 ? segment : currentPath + "\\" + segment;

                if (!nodes.TryGetValue(currentPath, out var node))
                {
                    node = new FolderNodeViewModel(
                        segment,
                        MediaLocationKind.Library,
                        currentPath,
                        0,
                        onSelected: OnNodeSelected);

                    nodes.Add(currentPath, node);
                    parent.Children.Add(node);
                }

                parent = node;
            }
        }

        // Same as the folder tree of the main window: siblings are sorted by name, not by path.
        FolderTreeRules.SortAllChildren(Roots);

        // The tree opens collapsed, showing the top-level folders like the library folder tree. The
        // path to the preselected folder is opened so that the current selection stays visible.
        root.IsExpanded = true;

        var selected = initialFolder is null ? root : nodes.GetValueOrDefault(initialFolder) ?? root;
        SelectedNode = selected;
        selected.IsSelected = true;

        if (!ReferenceEquals(selected, root))
        {
            FolderTreeRules.ExpandAncestors(Roots, selected);
        }
    }

    /// <summary>
    /// The folder the picker starts at for the files being moved: the folder of the primary selection
    /// when it is one of those files, otherwise the folder of the first one. Files can be selected from
    /// several folders while "全部媒体" or a search shows them together; the primary selection is the
    /// file the user started with, so its folder is the one the picker shows.
    /// </summary>
    public static string? SourceFolder(IReadOnlyList<MediaRecord> files, MediaRecord? primary)
    {
        ArgumentNullException.ThrowIfNull(files);

        if (files.Count == 0)
        {
            return null;
        }

        return (primary is not null && files.Contains(primary) ? primary : files[0]).Folder;
    }

    public ObservableCollection<FolderNodeViewModel> Roots { get; } = [];

    [ObservableProperty]
    private FolderNodeViewModel? _selectedNode;

    [ObservableProperty]
    private string? _errorText;

    /// <summary>Set when the user accepts the dialog; a null folder means the library root.</summary>
    public MoveToRequest? Result { get; private set; }

    /// <summary>Validates the selection and prepares the result.</summary>
    public bool TryAccept()
    {
        if (SelectedNode is null)
        {
            ErrorText = "请选择目标文件夹。";
            return false;
        }

        ErrorText = null;
        Result = new MoveToRequest(SelectedNode.Folder);
        return true;
    }

    // The tree view toggles IsSelected on the nodes; the selected one becomes the dialog result.
    private void OnNodeSelected(FolderNodeViewModel node)
    {
        if (node.IsSelected)
        {
            SelectedNode = node;
        }
    }
}
