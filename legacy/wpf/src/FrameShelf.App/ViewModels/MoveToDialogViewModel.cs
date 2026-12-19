using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 「移动到…」弹窗的状态：资源库下的各个文件夹构成一棵树，其首个节点为资源库根目录。
/// 该树遵循主窗口文件夹树的展示规则：同级文件夹按名称排序，并且树默认折叠，
/// 只展开到包含待移动文件的文件夹，使用户从这些文件所在的位置开始，而不是从资源库顶部开始。
/// 主窗口顶层文件夹由「置顶」记录的手动顺序在此不适用，
/// 因此同一个文件夹在这个选择框里总出现在同一位置。
/// </summary>
public sealed partial class MoveToDialogViewModel : ObservableObject
{
    /// <summary>创建弹窗状态，并在 <paramref name="initialFolder"/> 存在时预选它。</summary>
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

        // 与主窗口的文件夹树一致：同级文件夹按名称排序，而不是按路径。
        FolderTreeRules.SortAllChildren(Roots);

        // 树默认折叠，像资源库文件夹树那样只显示顶层文件夹。指向预选文件夹的路径会被展开，
        // 以便当前选中项保持可见。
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
    /// 待移动文件在选择框中起始所在的文件夹：如果主选中项属于这些文件，则为它的文件夹，
    /// 否则为第一个文件的文件夹。在「全部媒体」或搜索结果中，文件可能来自多个文件夹并一起显示；
    /// 主选中项是用户最先选中的文件，因此选择框显示它的文件夹。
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

    /// <summary>用户确认弹窗时设置；文件夹为 null 表示资源库根目录。</summary>
    public MoveToRequest? Result { get; private set; }

    /// <summary>校验选中项并准备结果。</summary>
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

    // 树视图会切换节点的 IsSelected；被选中的节点成为弹窗结果。
    private void OnNodeSelected(FolderNodeViewModel node)
    {
        if (node.IsSelected)
        {
            SelectedNode = node;
        }
    }
}
