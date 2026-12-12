using System.Collections.ObjectModel;
using System.ComponentModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The left-bottom panel that manages the library tag dictionary. Tags can only be created here;
/// they can also be renamed, deleted and organized into groups. Groups exist only to make the
/// dictionary easier to browse (here and in the "add tags" dialog); they never filter media.
/// </summary>
public partial class TagManagerViewModel : ObservableObject
{
    private readonly MainViewModel _owner;

    /// <summary>Keys of the collapsed sections; section headers start expanded.</summary>
    private readonly HashSet<long> _collapsedSections = [];

    private IReadOnlyList<TagGroup> _groups = [];

    /// <summary>Creates the tag manager for the given main view model.</summary>
    public TagManagerViewModel(MainViewModel owner)
    {
        _owner = owner ?? throw new ArgumentNullException(nameof(owner));
    }

    /// <summary>Tags grouped by tag group, with the "未分组" section last.</summary>
    public ObservableCollection<TagGroupNodeViewModel> Sections { get; } = [];

    /// <summary>Groups a new tag can be created in; always contains "未分组".</summary>
    public ObservableCollection<TagGroupOptionViewModel> TargetGroups { get; } = [];

    [ObservableProperty]
    private TagGroupOptionViewModel? _selectedTargetGroup;

    [ObservableProperty]
    private string _newTagName = string.Empty;

    /// <summary>True when the panel has anything to list (tags or groups).</summary>
    [ObservableProperty]
    private bool _hasContent;

    /// <summary>True when the library has at least one tag group.</summary>
    [ObservableProperty]
    private bool _hasGroups;

    /// <summary>Replaces the grouped tag list with the latest store contents.</summary>
    public void SetTags(IReadOnlyList<Tag> tags, IReadOnlyList<TagGroup>? groups = null)
    {
        ArgumentNullException.ThrowIfNull(tags);

        _groups = groups ?? [];
        HasGroups = _groups.Count > 0;

        PruneCollapsedSections();
        UpdateTargetGroups();

        var sections = TagGroupRules.Build(tags, _groups, _collapsedSections);

        foreach (var section in sections)
        {
            AttachCommands(section);
        }

        Sections.Clear();

        foreach (var section in sections)
        {
            Sections.Add(section);
        }

        HasContent = Sections.Count > 0;
    }

    /// <summary>Clears the list when the library closes.</summary>
    public void Reset()
    {
        Sections.Clear();
        TargetGroups.Clear();
        _groups = [];
        _collapsedSections.Clear();
        SelectedTargetGroup = null;
        NewTagName = string.Empty;
        HasContent = false;
        HasGroups = false;
    }

    [RelayCommand]
    private async Task AddTagAsync()
    {
        var store = _owner.Store;

        if (store is null || string.IsNullOrWhiteSpace(NewTagName))
        {
            return;
        }

        var targetGroupId = SelectedTargetGroup?.Id;

        try
        {
            await store.CreateTagAsync(NewTagName, targetGroupId);
            NewTagName = string.Empty;
            await _owner.RefreshTagsAsync();
            ExpandSection(targetGroupId);

            var groupName = FindGroupName(targetGroupId);

            _owner.SetStatus(groupName is null
                ? "已添加标签。"
                : $"已添加标签，并放入分组“{groupName}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"添加标签失败：{exception.Message}");
        }
    }

    [RelayCommand]
    private async Task CreateGroupAsync()
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        var name = _owner.Dialogs.PromptText("新建标签分组", "分组名称");

        if (string.IsNullOrWhiteSpace(name))
        {
            return;
        }

        try
        {
            var group = await store.CreateTagGroupAsync(name);
            await _owner.RefreshTagsAsync();

            var option = TargetGroups.FirstOrDefault(candidate => candidate.Id == group.Id);

            if (option is not null)
            {
                SelectedTargetGroup = option;
            }

            ExpandSection(group.Id);
            _owner.SetStatus($"已新建分组“{group.Name}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"新建分组失败：{exception.Message}");
        }
    }

    private async Task RenameTagAsync(Tag tag)
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        var name = _owner.Dialogs.PromptText("重命名标签", "标签名称", tag.Name);

        if (name is null)
        {
            return;
        }

        if (string.Equals(name.Trim(), tag.Name, StringComparison.Ordinal))
        {
            return;
        }

        try
        {
            await store.RenameTagAsync(tag.Id, name);
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已将标签重命名为“{name.Trim()}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"重命名标签失败：{exception.Message}");
        }
    }

    private async Task DeleteTagAsync(Tag tag)
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        var message = tag.MediaCount > 0
            ? $"标签“{tag.Name}”正被 {tag.MediaCount} 个媒体使用，删除后这些媒体将不再带有该标签。确定删除吗？"
            : $"确定删除标签“{tag.Name}”吗？";

        if (!_owner.Dialogs.Confirm(message, "删除标签"))
        {
            return;
        }

        try
        {
            await store.DeleteTagAsync(tag.Id);
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已删除标签“{tag.Name}”。");
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"删除标签失败：{exception.Message}");
        }
    }

    private async Task RenameGroupAsync(TagGroup group)
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        var name = _owner.Dialogs.PromptText("重命名分组", "分组名称", group.Name);

        if (name is null)
        {
            return;
        }

        if (string.Equals(name.Trim(), group.Name, StringComparison.Ordinal))
        {
            return;
        }

        try
        {
            await store.RenameTagGroupAsync(group.Id, name);
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已将分组重命名为“{name.Trim()}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"重命名分组失败：{exception.Message}");
        }
    }

    private async Task DeleteGroupAsync(TagGroup group, int tagCount)
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        var message = tagCount > 0
            ? $"分组“{group.Name}”下有 {tagCount} 个标签，删除分组后这些标签会变为未分组，标签本身不会被删除。确定删除吗？"
            : $"确定删除分组“{group.Name}”吗？";

        if (!_owner.Dialogs.Confirm(message, "删除分组"))
        {
            return;
        }

        try
        {
            await store.DeleteTagGroupAsync(group.Id);
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已删除分组“{group.Name}”。");
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"删除分组失败：{exception.Message}");
        }
    }

    private async Task MoveTagToGroupAsync(Tag tag, long? groupId)
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        try
        {
            await store.SetTagGroupAsync(tag.Id, groupId);
            await _owner.RefreshTagsAsync();
            ExpandSection(groupId);

            var groupName = FindGroupName(groupId);

            _owner.SetStatus(groupName is null
                ? $"已将标签“{tag.Name}”移出分组。"
                : $"已将标签“{tag.Name}”移到分组“{groupName}”。");
        }
        catch (Exception exception) when (exception is InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"移动标签失败：{exception.Message}");
        }
    }

    /// <summary>Wires the row commands and the "移到分组" entries of a freshly built section.</summary>
    private void AttachCommands(TagGroupNodeViewModel section)
    {
        section.PropertyChanged += OnSectionPropertyChanged;

        if (section.Id is { } groupId)
        {
            var group = new TagGroup(groupId, section.Name);

            section.RenameCommand = new AsyncRelayCommand(() => RenameGroupAsync(group));
            section.DeleteCommand = new AsyncRelayCommand(() => DeleteGroupAsync(group, section.Tags.Count));
        }

        foreach (var row in section.Tags)
        {
            var tag = row.Tag;

            row.RenameCommand = new AsyncRelayCommand(() => RenameTagAsync(tag));
            row.DeleteCommand = new AsyncRelayCommand(() => DeleteTagAsync(tag));
            row.MoveTargets = TagGroupRules.BuildMoveTargets(
                tag,
                _groups,
                targetGroupId => new AsyncRelayCommand(() => MoveTagToGroupAsync(tag, targetGroupId)));
        }
    }

    private void OnSectionPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (sender is not TagGroupNodeViewModel section
            || e.PropertyName != nameof(TagGroupNodeViewModel.IsExpanded))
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

    private void UpdateTargetGroups()
    {
        var previousGroupId = SelectedTargetGroup?.Id;

        TargetGroups.Clear();

        foreach (var option in TagGroupRules.BuildOptions(_groups))
        {
            TargetGroups.Add(option);
        }

        // Keep the chosen group across refreshes; it falls back to "未分组" when it was deleted.
        SelectedTargetGroup = TargetGroups.FirstOrDefault(option => option.Id == previousGroupId)
            ?? TargetGroups[0];
    }

    private void PruneCollapsedSections()
    {
        var valid = _groups.Select(group => group.Id).Append(TagGroupRules.UngroupedKey).ToHashSet();

        _collapsedSections.RemoveWhere(key => !valid.Contains(key));
    }

    private void ExpandSection(long? groupId)
    {
        if (groupId is not { } id)
        {
            return;
        }

        var section = Sections.FirstOrDefault(candidate => candidate.Id == id);

        if (section is not null)
        {
            // Setting the property also removes the section from the collapsed set.
            section.IsExpanded = true;
        }
    }

    private string? FindGroupName(long? groupId) =>
        groupId is { } id
            ? _groups.FirstOrDefault(group => group.Id == id)?.Name
            : null;
}
