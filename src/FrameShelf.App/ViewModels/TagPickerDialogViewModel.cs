using System.Collections.ObjectModel;
using System.ComponentModel;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// State of the "add tags" dialog: the library tags as a searchable check list, grouped exactly like
/// the tag manager so that a tag is easy to find in a long dictionary. Tags that all selected media
/// items already carry are listed as applied and cannot be checked again.
/// </summary>
public sealed partial class TagPickerDialogViewModel : ObservableObject
{
    private readonly List<TagPickerItemViewModel> _allItems;
    private readonly IReadOnlyList<TagGroup> _groups;
    private readonly IReadOnlyDictionary<long, string> _groupNames;

    /// <summary>Keys of the collapsed sections; searching expands every section.</summary>
    private readonly HashSet<long> _collapsedSections = [];

    /// <summary>
    /// Creates the dialog state. <paramref name="groups"/> are the library tag groups,
    /// <paramref name="assignedTagIds"/> are the tags carried by every selected item,
    /// <paramref name="partiallyAssignedTagIds"/> the tags carried by only some of them.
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

    /// <summary>The tags matching the current search text, in name order.</summary>
    public ObservableCollection<TagPickerItemViewModel> Items { get; } = [];

    /// <summary>The same tags as <see cref="Items"/>, arranged in the sections shown by the dialog.</summary>
    public ObservableCollection<TagPickerGroupViewModel> Groups { get; } = [];

    /// <summary>Tags accepted by the dialog; only tags that were not applied yet are returned.</summary>
    public IReadOnlyList<Tag> Result { get; private set; } = [];

    public int MediaCount { get; }

    public string HintText => MediaCount > 1
        ? $"勾选要添加到这 {MediaCount} 项媒体的标签。"
        : "勾选要添加到所选媒体的标签。";

    [ObservableProperty]
    private string _searchText = string.Empty;

    /// <summary>When false, tags that are already applied to the whole selection are hidden.</summary>
    [ObservableProperty]
    private bool _showAssignedTags;

    [ObservableProperty]
    private string _summaryText = "还未选择标签";

    [ObservableProperty]
    private bool _hasVisibleItems;

    [ObservableProperty]
    private string _emptyText = string.Empty;

    /// <summary>True when at least one tag that is not applied yet is checked.</summary>
    public bool CanAccept => _allItems.Any(item => item.IsChecked && !item.IsAssigned);

    /// <summary>Validates the selection and prepares <see cref="Result"/>.</summary>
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
    /// A tag matches by its own name or by the name of its group, so searching "题材" lists every tag
    /// of that group: the group names are part of what the user is looking for.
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

            // Unlike the tag manager, the picker hides groups that have nothing left to show.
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

        // While a search is active every section is open, otherwise a match could stay hidden
        // behind a collapsed header.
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