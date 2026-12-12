using System.Collections.ObjectModel;
using System.Windows.Input;
using CommunityToolkit.Mvvm.ComponentModel;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One section of the tag manager: a tag group, or the "未分组" section for tags without a group.
/// The section header can be collapsed; the manager keeps that state while the list is rebuilt.
/// </summary>
public partial class TagGroupNodeViewModel : ObservableObject
{
    /// <summary>Creates a section. A null <paramref name="id"/> is the "未分组" section.</summary>
    public TagGroupNodeViewModel(long? id, string name, bool showHeader, bool isExpanded = true)
    {
        Id = id;
        Name = name;
        ShowHeader = showHeader;
        _isExpanded = isExpanded;
    }

    /// <summary>Group id, or null for the "未分组" section.</summary>
    public long? Id { get; }

    public string Name { get; }

    /// <summary>
    /// False only when the library has no groups at all: the single section is then shown as a plain
    /// list, without a header.
    /// </summary>
    public bool ShowHeader { get; }

    public bool IsUngrouped => Id is null;

    /// <summary>False for "未分组", which cannot be renamed or deleted.</summary>
    public bool CanManage => Id is not null;

    /// <summary>Identity used to remember the collapsed state; includes the "未分组" section.</summary>
    public long Key => Id ?? TagGroupRules.UngroupedKey;

    public string HeaderText => $"{Name}（{Tags.Count}）";

    public string ToolTip => IsUngrouped
        ? "没有分组的标签"
        : $"分组“{Name}”，点击折叠或展开，右键可重命名或删除";

    public ObservableCollection<TagRowViewModel> Tags { get; } = [];

    public ICommand? RenameCommand { get; set; }

    public ICommand? DeleteCommand { get; set; }

    [ObservableProperty]
    private bool _isExpanded;
}
