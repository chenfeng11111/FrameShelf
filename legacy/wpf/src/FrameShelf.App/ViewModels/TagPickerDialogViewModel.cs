using System.Collections.ObjectModel;
using System.ComponentModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 「添加标签」弹窗的状态：资源库标签以可搜索的复选列表呈现，分组方式与标签管理器完全一致，
/// 以便在很长的字典中轻松找到标签。所有选中项均已带有的标签会列为已应用，并且不能再次勾选。
/// </summary>
public sealed partial class TagPickerDialogViewModel : ObservableObject
{
    private readonly List<TagPickerItemViewModel> _allItems;
    private readonly IReadOnlyList<TagGroup> _groups;
    private readonly IReadOnlyDictionary<long, string> _groupNames;

    /// <summary>已折叠分区的键；搜索时会展开所有分区。</summary>
    private readonly HashSet<long> _collapsedSections = [];

    /// <summary>
    /// 创建弹窗状态。<paramref name="groups"/> 是资源库的标签分组，
    /// <paramref name="assignedTagIds"/> 是所有选中项都带有的标签，
    /// <paramref name="partiallyAssignedTagIds"/> 是只有部分选中项带有的标签。
    /// </summary>
    public TagPickerDialogViewModel(
        IReadOnlyList<Tag> tags,
        IReadOnlyList<TagGroup> groups,
        IReadOnlyCollection<long> assignedTagIds,
        IReadOnlyCollection<long> partiallyAssignedTagIds,
        int mediaCount)
    {
        ArgumentNullException.ThrowIfNull(tags);
        ArgumentNullException.ThrowIfNull(groups);
        ArgumentNullException.ThrowIfNull(assignedTagIds);
        ArgumentNullException.ThrowIfNull(partiallyAssignedTagIds);

        MediaCount = Math.Max(mediaCount, 0);
        _groups = groups.OrderBy(group => group.Name, NaturalStringComparer.Instance).ToList();
        _groupNames = _groups.ToDictionary(group => group.Id, group => group.Name);

        var assigned = assignedTagIds.ToHashSet();
        var partiallyAssigned = partiallyAssignedTagIds.ToHashSet();

        _allItems = tags
            .OrderBy(tag => tag.Name, StringComparer.CurrentCultureIgnoreCase)
            .Select(tag => new TagPickerItemViewModel(
                tag,
                assigned.Contains(tag.Id),
                partiallyAssigned.Contains(tag.Id),
                OnItemCheckedChanged))
            .ToList();

        RebuildItems();
    }

    /// <summary>与当前搜索文本匹配的标签，按名称排序。</summary>
    public ObservableCollection<TagPickerItemViewModel> Items { get; } = [];

    /// <summary>与 <see cref="Items"/> 相同的标签，按弹窗中显示的分区排列。</summary>
    public ObservableCollection<TagPickerGroupViewModel> Groups { get; } = [];

    /// <summary>弹窗确认的标签；只返回尚未应用的标签。</summary>
    public IReadOnlyList<Tag> Result { get; private set; } = [];

    public int MediaCount { get; }

    public string HintText => MediaCount > 1
        ? $"勾选要添加到这 {MediaCount} 项媒体的标签。"
        : "勾选要添加到所选媒体的标签。";

    [ObservableProperty]
    private string _searchText = string.Empty;

    /// <summary>为 false 时，已应用到全部选中项的标签会被隐藏。</summary>
    [ObservableProperty]
    private bool _showAssignedTags;

    [ObservableProperty]
    private string _summaryText = "还未选择标签";

    [ObservableProperty]
    private bool _hasVisibleItems;

    [ObservableProperty]
    private string _emptyText = string.Empty;

    /// <summary>当至少勾选了一个尚未应用的标签时为 true。</summary>
    public bool CanAccept => _allItems.Any(item => item.IsChecked && !item.IsAssigned);

    /// <summary>校验选中项并准备 <see cref="Result"/>。</summary>
    public bool TryAccept()
    {
        var selected = _allItems
            .Where(item => item.IsChecked && !item.IsAssigned)
            .Select(item => item.Tag)
            .ToList();

        if (selected.Count == 0)
        {
            SummaryText = "请至少选择一个要添加的标签。";
            return false;
        }

        Result = selected;
        return true;
    }

    partial void OnSearchTextChanged(string value) => RebuildItems();

    partial void OnShowAssignedTagsChanged(bool value) => RebuildItems();

    private void RebuildItems()
    {
        var keyword = SearchText.Trim();

        Items.Clear();

        foreach (var item in _allItems)
        {
            if (item.IsAssigned && !ShowAssignedTags)
            {
                continue;
            }

            if (!Matches(item, keyword))
            {
                continue;
            }

            Items.Add(item);
        }

        RebuildGroups(keyword);

        HasVisibleItems = Items.Count > 0;
        EmptyText = BuildEmptyText();
        UpdateSummary();
    }

    /// <summary>
    /// 标签按自身名称或其所属分组的名称匹配，因此搜索「题材」会列出该分组下的所有标签：
    /// 分组名称也是用户查找内容的一部分。
    /// </summary>
    private bool Matches(TagPickerItemViewModel item, string keyword)
    {
        if (keyword.Length == 0)
        {
            return true;
        }

        if (item.Name.Contains(keyword, StringComparison.CurrentCultureIgnoreCase))
        {
            return true;
        }

        return item.GroupId is { } groupId
            && _groupNames.TryGetValue(groupId, out var groupName)
            && groupName.Contains(keyword, StringComparison.CurrentCultureIgnoreCase);
    }

    private void RebuildGroups(string keyword)
    {
        Groups.Clear();

        var showHeader = _groups.Count > 0;

        foreach (var group in _groups)
        {
            var items = Items.Where(item => item.GroupId == group.Id).ToList();

            // 与标签管理器不同，选择框会隐藏已无可显示内容的分组。
            if (items.Count > 0)
            {
                Groups.Add(CreateSection(group.Id, group.Name, items, showHeader, keyword));
            }
        }

        var ungrouped = Items
            .Where(item => item.GroupId is not { } groupId || !_groupNames.ContainsKey(groupId))
            .ToList();

        if (ungrouped.Count > 0)
        {
            Groups.Add(CreateSection(null, TagGroupRules.UngroupedName, ungrouped, showHeader, keyword));
        }
    }

    private TagPickerGroupViewModel CreateSection(
        long? groupId,
        string name,
        IReadOnlyList<TagPickerItemViewModel> items,
        bool showHeader,
        string keyword)
    {
        var key = groupId ?? TagGroupRules.UngroupedKey;

        // 搜索进行中时所有分区都展开，否则匹配项可能藏在折叠的标题栏后面。
        var isExpanded = keyword.Length > 0 || !_collapsedSections.Contains(key);

        var section = new TagPickerGroupViewModel(groupId, name, showHeader, isExpanded, items);

        section.PropertyChanged += OnSectionPropertyChanged;

        return section;
    }

    private void OnSectionPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (sender is not TagPickerGroupViewModel section
            || e.PropertyName != nameof(TagPickerGroupViewModel.IsExpanded)
            || SearchText.Trim().Length > 0)
        {
            return;
        }

        if (section.IsExpanded)
        {
            _collapsedSections.Remove(section.Key);
        }
        else
        {
            _collapsedSections.Add(section.Key);
        }
    }

    private string BuildEmptyText()
    {
        if (_allItems.Count == 0)
        {
            return "标签库中还没有标签，请先在左下「标签管理」中新建。";
        }

        if (!ShowAssignedTags && _allItems.All(item => item.IsAssigned))
        {
            return "所选媒体的标签都已添加。";
        }

        return "没有匹配的标签。";
    }

    private void UpdateSummary()
    {
        var count = _allItems.Count(item => item.IsChecked && !item.IsAssigned);

        SummaryText = count == 0 ? "还未选择标签" : $"已选择 {count} 个标签";
        OnPropertyChanged(nameof(CanAccept));
    }

    private void OnItemCheckedChanged() => UpdateSummary();
}