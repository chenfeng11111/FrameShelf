using CommunityToolkit.Mvvm.ComponentModel;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 「添加标签」弹窗中的一个分区：一个标签分组，或「未分组」分区。分区可以折叠，
/// 搜索时会展开它们，以免匹配项被标题栏遮住。
/// </summary>
public partial class TagPickerGroupViewModel : ObservableObject
{
    /// <summary>创建一个分区。<paramref name="id"/> 为 null 时即「未分组」分区。</summary>
    public TagPickerGroupViewModel(
        long? id,
        string name,
        bool showHeader,
        bool isExpanded,
        IReadOnlyList<TagPickerItemViewModel> items)
    {
        Id = id;
        Name = name ?? throw new ArgumentNullException(nameof(name));
        ShowHeader = showHeader;
        Items = items ?? throw new ArgumentNullException(nameof(items));
        _isExpanded = isExpanded;
    }

    public long? Id { get; }

    public string Name { get; }

    /// <summary>仅当资源库完全没有分组时为 false，此时列表保持平铺。</summary>
    public bool ShowHeader { get; }

    public long Key => Id ?? TagGroupRules.UngroupedKey;

    public IReadOnlyList<TagPickerItemViewModel> Items { get; }

    public string HeaderText => $"{Name}（{Items.Count}）";

    [ObservableProperty]
    private bool _isExpanded;
}
