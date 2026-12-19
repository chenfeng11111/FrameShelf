using System.Windows.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 构建标签管理器和「添加标签」弹窗中的分组标签列表。分组只是组织标签字典的一种方式：
/// 标签列在其所属分组之下，没有分组（或其分组已不存在）的标签列在「未分组」之下。
/// </summary>
public static class TagGroupRules
{
    /// <summary>「未分组」分区使用的键，该分区没有数据库行。</summary>
    public const long UngroupedKey = -1;

    public const string UngroupedName = "未分组";

    /// <summary>
    /// 返回标签管理器的分组分区：按名称自然排序的每个分组（包括空分组），
    /// 存在未分组标签时其后是「未分组」。当资源库中完全没有分组时，
    /// 标签会作为一个无标题栏的单一分区显示，效果与平铺列表完全一致。
    /// </summary>
    public static IReadOnlyList<TagGroupNodeViewModel> Build(
        IReadOnlyList<Tag> tags,
        IReadOnlyList<TagGroup>? groups = null,
        IReadOnlySet<long>? collapsedGroupKeys = null)
    {
        ArgumentNullException.ThrowIfNull(tags);

        var orderedGroups = OrderGroups(groups);
        var buckets = orderedGroups.ToDictionary(group => group.Id, _ => new List<Tag>());
        var ungrouped = new List<Tag>();

        foreach (var tag in tags.OrderBy(tag => tag.Name, StringComparer.CurrentCultureIgnoreCase))
        {
            if (tag.GroupId is { } groupId && buckets.TryGetValue(groupId, out var bucket))
            {
                bucket.Add(tag);
            }
            else
            {
                ungrouped.Add(tag);
            }
        }

        var showHeader = orderedGroups.Count > 0;
        var sections = new List<TagGroupNodeViewModel>(orderedGroups.Count + 1);

        foreach (var group in orderedGroups)
        {
            var section = new TagGroupNodeViewModel(
                group.Id,
                group.Name,
                showHeader,
                isExpanded: IsExpanded(collapsedGroupKeys, group.Id));

            foreach (var tag in buckets[group.Id])
            {
                section.Tags.Add(new TagRowViewModel(tag));
            }

            sections.Add(section);
        }

        if (ungrouped.Count > 0)
        {
            var section = new TagGroupNodeViewModel(
                null,
                UngroupedName,
                showHeader,
                isExpanded: IsExpanded(collapsedGroupKeys, UngroupedKey));

            foreach (var tag in ungrouped)
            {
                section.Tags.Add(new TagRowViewModel(tag));
            }

            sections.Add(section);
        }

        return sections;
    }

    /// <summary>
    /// 构建标签管理器「加到分组」选择框的选项：「未分组」在最前，
    /// 其后是按名称自然排序的各分组。
    /// </summary>
    public static IReadOnlyList<TagGroupOptionViewModel> BuildOptions(IReadOnlyList<TagGroup>? groups)
    {
        var options = new List<TagGroupOptionViewModel> { new(null, UngroupedName) };

        foreach (var group in OrderGroups(groups))
        {
            options.Add(new TagGroupOptionViewModel(group.Id, group.Name));
        }

        return options;
    }

    /// <summary>
    /// 构建标签的「移到分组」条目：其他每个分组，以及标签当前位于某个分组时附加的「未分组」。
    /// <paramref name="commandFactory"/> 接收目标分组 ID（「未分组」为 null）。
    /// </summary>
    public static IReadOnlyList<TagMoveTargetViewModel> BuildMoveTargets(
        Tag tag,
        IReadOnlyList<TagGroup>? groups,
        Func<long?, ICommand> commandFactory)
    {
        ArgumentNullException.ThrowIfNull(tag);
        ArgumentNullException.ThrowIfNull(commandFactory);

        var orderedGroups = OrderGroups(groups);
        var currentGroupId = tag.GroupId is { } groupId && orderedGroups.Any(group => group.Id == groupId)
            ? groupId
            : (long?)null;

        var targets = new List<TagMoveTargetViewModel>(orderedGroups.Count + 1);

        foreach (var group in orderedGroups)
        {
            if (group.Id == currentGroupId)
            {
                continue;
            }

            targets.Add(new TagMoveTargetViewModel(group.Name, group.Id, commandFactory(group.Id)));
        }

        if (currentGroupId is not null)
        {
            targets.Add(new TagMoveTargetViewModel(UngroupedName, null, commandFactory(null)));
        }

        return targets;
    }

    /// <summary>分组始终按名称、以与文件夹相同的自然排序列出。</summary>
    private static List<TagGroup> OrderGroups(IReadOnlyList<TagGroup>? groups) =>
        groups is null
            ? []
            : groups.OrderBy(group => group.Name, NaturalStringComparer.Instance).ToList();

    /// <summary>分区初始为展开；只有用户折叠过的分区才处于关闭状态。</summary>
    private static bool IsExpanded(IReadOnlySet<long>? collapsedGroupKeys, long key) =>
        collapsedGroupKeys is null || !collapsedGroupKeys.Contains(key);
}
