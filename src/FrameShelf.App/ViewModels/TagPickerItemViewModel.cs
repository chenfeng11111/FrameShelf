using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>One selectable tag in the "add tags" dialog.</summary>
public partial class TagPickerItemViewModel : ObservableObject
{
    private readonly Action _onCheckedChanged;

    /// <summary>
    /// Creates an item. A tag that every selected media item already carries is listed as applied and
    /// can no longer be checked.
    /// </summary>
    public TagPickerItemViewModel(
        Tag tag,
        bool isAssigned,
        bool isPartiallyAssigned,
        Action onCheckedChanged)
    {
        Tag = tag ?? throw new ArgumentNullException(nameof(tag));
        _onCheckedChanged = onCheckedChanged ?? throw new ArgumentNullException(nameof(onCheckedChanged));
        IsAssigned = isAssigned;
        IsPartiallyAssigned = !isAssigned && isPartiallyAssigned;
        _isChecked = isAssigned;
    }

    public Tag Tag { get; }

    public long Id => Tag.Id;

    public string Name => Tag.Name;

    /// <summary>Group of the tag in the tag manager, or null when it is not grouped.</summary>
    public long? GroupId => Tag.GroupId;

    public string DisplayText => $"{Name}（{Tag.MediaCount}）";

    /// <summary>True when every selected media item already carries the tag.</summary>
    public bool IsAssigned { get; }

    /// <summary>True when only some of the selected media items carry the tag.</summary>
    public bool IsPartiallyAssigned { get; }

    /// <summary>False for tags that are already applied; they are shown but cannot be checked.</summary>
    public bool IsSelectable => !IsAssigned;

    public string StateText => IsAssigned
        ? "已添加"
        : IsPartiallyAssigned ? "部分已添加" : string.Empty;

    public bool HasStateText => IsAssigned || IsPartiallyAssigned;

    [ObservableProperty]
    private bool _isChecked;

    partial void OnIsCheckedChanged(bool value) => _onCheckedChanged();
}