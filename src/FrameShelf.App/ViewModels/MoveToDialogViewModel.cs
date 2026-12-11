using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// State of the "move to" dialog: the library folders as a tree whose first node is the library root.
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

        foreach (var folder in folders.OrderBy(path => path, StringComparer.OrdinalIgnoreCase))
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

        // The dialog shows the whole hierarchy expanded, unlike the folder tree of the main window.
        foreach (var node in EnumerateNodes(Roots))
        {
            node.IsExpanded = true;
        }

        var selected = initialFolder is null ? root : nodes.GetValueOrDefault(initialFolder) ?? root;
        SelectedNode = selected;
        selected.IsSelected = true;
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
