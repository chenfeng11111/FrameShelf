using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>浏览区标签筛选弹窗中的一个复选框。</summary>
public partial class TagFilterItemViewModel : ObservableObject
{
    /// <summary>为某个资源库标签创建筛选项。</summary>
    public TagFilterItemViewModel(Tag tag)
    {
        ArgumentNullException.ThrowIfNull(tag);

        Id = tag.Id;
        Name = tag.Name;
        Count = tag.MediaCount;
    }

    public long Id { get; }

    public string Name { get; }

    public string DisplayText => $"{Name}（{Count}）";

    [ObservableProperty]
    private int _count;

    [ObservableProperty]
    private bool _isChecked;

    partial void OnCountChanged(int value) =>
        OnPropertyChanged(nameof(DisplayText));
}
