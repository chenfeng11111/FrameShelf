using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// A node of the folder tree. Null <see cref="LocationKind"/> marks the "全部媒体" node that clears
/// the folder filter. "外部引用" keeps the location kind but no folder.
/// </summary>
public partial class FolderNodeViewModel : ObservableObject
{
    private readonly Action<FolderNodeViewModel>? _onSelected;

    /// <summary>
    /// Creates a folder node. <paramref name="count"/> is the number of media stored directly in the
    /// folder; media in subfolders is not counted.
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

    /// <summary>True for the "全部媒体" node.</summary>
    public bool IsRoot { get; }

    public ObservableCollection<FolderNodeViewModel> Children { get; } = [];

    /// <summary>
    /// Number of media in this folder and every descendant folder. Used by actions that affect the
    /// whole subtree, such as deleting a folder.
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
