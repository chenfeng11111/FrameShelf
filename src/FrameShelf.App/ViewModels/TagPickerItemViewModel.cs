using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>「添加标签」弹窗中一个可选择的标签。</summary>
public partial class TagPickerItemViewModel : ObservableObject
{
    private readonly Action _onCheckedChanged;

    /// <summary>
    /// 创建一个条目。所有选中媒体项都已带有的标签会列为已应用，
    /// 并且不能再被勾选。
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

    /// <summary>标签在标签管理器中的分组；未分组时为 null。</summary>
    public long? GroupId => Tag.GroupId;

    public string DisplayText => $"{Name}（{Tag.MediaCount}）";

    /// <summary>当所有选中媒体项都已带有该标签时为 true。</summary>
    public bool IsAssigned { get; }

    /// <summary>当只有部分选中媒体项带有该标签时为 true。</summary>
    public bool IsPartiallyAssigned { get; }

    /// <summary>已应用的标签为 false；它们仍会显示，但不能勾选。</summary>
    public bool IsSelectable => !IsAssigned;

    public string StateText => IsAssigned
        ? "已添加"
        : IsPartiallyAssigned ? "部分已添加" : string.Empty;

    public bool HasStateText => IsAssigned || IsPartiallyAssigned;

    [ObservableProperty]
    private bool _isChecked;

    partial void OnIsCheckedChanged(bool value) => _onCheckedChanged();
}