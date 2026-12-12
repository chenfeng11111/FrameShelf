using System.Windows.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// Builds the grouped tag lists of the tag manager and the "add tags" dialog. Grouping is only a
/// way to organize the tag dictionary: a tag is listed under its group, and a tag without a group
/// (or whose group no longer exists) is listed under "未分组".
/// </summary>
public static class TagGroupRules
{
    /// <summary>Key used for the "未分组" section, which has no database row.</summary>
    public const long UngroupedKey = -1;

    public const string UngroupedName = "未分组";

    /// <summary>
    /// Returns the group sections of the tag manager: every group in natural name order, empty groups
    /// included, followed by "未分组" when ungrouped tags exist. When the library has no groups at
    /// all, the tags are shown as a single headerless section, exactly like a flat list.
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
    /// Builds the choices of the "add to group" picker of the tag manager: "未分组" first, then the
    /// groups in natural name order.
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
    /// Builds the "移到分组" entries of a tag: every other group, plus "未分组" when the tag is
    /// currently in a group. <paramref name="commandFactory"/> receives the target group id (null
    /// for "未分组").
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

    /// <summary>Groups are always listed by name in the same natural order as folders.</summary>
    private static List<TagGroup> OrderGroups(IReadOnlyList<TagGroup>? groups) =>
        groups is null
            ? []
            : groups.OrderBy(group => group.Name, NaturalStringComparer.Instance).ToList();

    /// <summary>Sections start expanded; only the ones the user collapsed are closed.</summary>
    private static bool IsExpanded(IReadOnlySet<long>? collapsedGroupKeys, long key) =>
        collapsedGroupKeys is null || !collapsedGroupKeys.Contains(key);
}
