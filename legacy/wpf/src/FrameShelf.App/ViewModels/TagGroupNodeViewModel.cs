using System.Collections.ObjectModel;
using System.Windows.Input;
using CommunityToolkit.Mvvm.ComponentModel;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 标签管理器中的一个分区：一个标签分组，或用于无分组标签的「未分组」分区。
/// 分区标题栏可以折叠；列表重建时管理器会保留该状态。
/// </summary>
public partial class TagGroupNodeViewModel : ObservableObject
{
    /// <summary>创建一个分区。<paramref name="id"/> 为 null 时即「未分组」分区。</summary>
    public TagGroupNodeViewModel(long? id, string name, bool showHeader, bool isExpanded = true)
    {
        Id = id;
        Name = name;
        ShowHeader = showHeader;
        _isExpanded = isExpanded;
    }

    /// <summary>分组 ID；「未分组」分区为 null。</summary>
    public long? Id { get; }

    public string Name { get; }

    /// <summary>
    /// 仅当资源库中完全没有分组时为 false：此时唯一的那个分区会作为普通列表显示，
    /// 不带标题栏。
    /// </summary>
    public bool ShowHeader { get; }

    public bool IsUngrouped => Id is null;

    /// <summary>「未分组」为 false，它不能重命名或删除。</summary>
    public bool CanManage => Id is not null;

    /// <summary>用于记住折叠状态的标识；包含「未分组」分区。</summary>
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
