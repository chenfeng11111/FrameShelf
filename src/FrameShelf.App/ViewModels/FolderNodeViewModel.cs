using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 文件夹树的一个节点。<see cref="LocationKind"/> 为 null 时表示「全部媒体」节点，用于清除
/// 文件夹筛选。「外部引用」保留位置类型，但不对应任何文件夹。
/// </summary>
public partial class FolderNodeViewModel : ObservableObject
{
    private readonly Action<FolderNodeViewModel>? _onSelected;

    /// <summary>
    /// 创建一个文件夹节点。<paramref name="count"/> 是直接存放在该文件夹中的媒体数量；
    /// 子文件夹中的媒体不计入其中。
    /// </summary>
    public FolderNodeViewModel(
        string label,
        MediaLocationKind? locationKind,
        string? folder,
        int count,
        bool isRoot = false,
        Action<FolderNodeViewModel>? onSelected = null)
    {
        Label = label;
        LocationKind = locationKind;
        Folder = folder;
        Count = count;
        IsRoot = isRoot;
        _onSelected = onSelected;
    }

    public string Label { get; }

    public MediaLocationKind? LocationKind { get; }

    public string? Folder { get; }

    /// <summary>「全部媒体」节点为 true。</summary>
    public bool IsRoot { get; }

    public ObservableCollection<FolderNodeViewModel> Children { get; } = [];

    /// <summary>
    /// 该文件夹及其全部后代文件夹中的媒体数量。供影响整个子树的操作使用，例如删除文件夹。
    /// </summary>
    public int RecursiveCount => Count + Children.Sum(child => child.RecursiveCount);

    [ObservableProperty]
    private int _count;

    [ObservableProperty]
    private bool _isExpanded;

    [ObservableProperty]
    private bool _isSelected;

    partial void OnIsSelectedChanged(bool value)
    {
        if (value)
        {
            _onSelected?.Invoke(this);
        }
    }
}
