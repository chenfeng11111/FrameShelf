using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>One check box in the browser tag filter popup.</summary>
public partial class TagFilterItemViewModel : ObservableObject
{
    /// <summary>Creates a filter item for a library tag.</summary>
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
