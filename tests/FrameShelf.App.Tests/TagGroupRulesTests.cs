using System.Windows.Input;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class TagGroupRulesTests
{
    private static readonly TagGroup Scenes = new(10, "Scenes");
    private static readonly TagGroup Styles = new(11, "Styles");

    [Fact]
    public void TagsWithoutGroupsFormOnePlainSection()
    {
        var sections = TagGroupRules.Build(
        [
            new Tag(1, "beta", 1),
            new Tag(2, "Alpha", 1)
        ]);

        var section = Assert.Single(sections);

        Assert.False(section.ShowHeader);
        Assert.True(section.IsUngrouped);
        Assert.Equal(TagGroupRules.UngroupedKey, section.Key);
        Assert.Equal(["Alpha", "beta"], section.Tags.Select(row => row.Name));
    }

    [Fact]
    public void GroupsAreListedByNameAndUngroupedTagsComeLast()
    {
        var sections = TagGroupRules.Build(
        [
            new Tag(1, "Forest", 1, Scenes.Id),
            new Tag(2, "Mono", 1, Styles.Id),
            new Tag(3, "Misc", 1)
        ],
        [Styles, Scenes]);

        Assert.Equal(["Scenes", "Styles", TagGroupRules.UngroupedName], sections.Select(s => s.Name));
        Assert.All(sections, section => Assert.True(section.ShowHeader));
        Assert.Equal(["Forest"], sections[0].Tags.Select(row => row.Name));
        Assert.Equal([Styles.Id], sections[1].Tags.Select(row => row.GroupId));
        Assert.Equal(["Misc"], sections[2].Tags.Select(row => row.Name));
    }

    [Fact]
    public void TagsAreSortedByNameInsideTheirGroup()
    {
        var sections = TagGroupRules.Build(
        [
            new Tag(1, "zeta", 1, Scenes.Id),
            new Tag(2, "Alpha", 1, Scenes.Id),
            new Tag(3, "beta", 1, Scenes.Id)
        ],
        [Scenes]);

        Assert.Equal(["Alpha", "beta", "zeta"], sections[0].Tags.Select(row => row.Name));
    }

    [Fact]
    public void EmptyGroupsAreShownSoThatTheyCanBeFilled()
    {
        var sections = TagGroupRules.Build([], [Scenes, Styles]);

        Assert.Equal(["Scenes", "Styles"], sections.Select(section => section.Name));
        Assert.All(sections, section => Assert.Empty(section.Tags));
        Assert.DoesNotContain(sections, section => section.IsUngrouped);
    }

    [Fact]
    public void TagsOfAMissingGroupFallBackToUngrouped()
    {
        var sections = TagGroupRules.Build(
        [
            new Tag(1, "Forest", 1, GroupId: 99)
        ],
        [Scenes]);

        var ungrouped = sections.Single(section => section.IsUngrouped);

        Assert.Equal(["Forest"], ungrouped.Tags.Select(row => row.Name));
    }

    [Fact]
    public void PreviouslyCollapsedSectionsStayCollapsed()
    {
        var sections = TagGroupRules.Build(
        [
            new Tag(1, "Forest", 1, Scenes.Id),
            new Tag(2, "Misc", 1)
        ],
        [Scenes],
        new HashSet<long> { Scenes.Id });

        Assert.False(sections[0].IsExpanded);
        Assert.True(sections[1].IsExpanded);
    }

    [Fact]
    public void TargetGroupOptionsPutUngroupedFirstAndFollowNameOrder()
    {
        var options = TagGroupRules.BuildOptions([Styles, Scenes]);

        Assert.Equal([TagGroupRules.UngroupedName, "Scenes", "Styles"], options.Select(option => option.Name));
        Assert.Null(options[0].Id);
        Assert.Equal([Scenes.Id, Styles.Id], options.Skip(1).Select(option => option.Id));
    }

    [Fact]
    public void MoveTargetsOfferEveryOtherGroupAndUngroupedWhenGrouped()
    {
        var command = new RelayCommand(() => { });

        var targets = TagGroupRules.BuildMoveTargets(
            new Tag(1, "Forest", 0, Scenes.Id),
            [Styles, Scenes],
            _ => command);

        Assert.Equal(["Styles", TagGroupRules.UngroupedName], targets.Select(target => target.Name));
        Assert.Equal([Styles.Id, null], targets.Select(target => target.GroupId));
    }

    [Fact]
    public void UngroupedTagsCanOnlyBeMovedIntoGroups()
    {
        ICommand command = new RelayCommand(() => { });

        var targets = TagGroupRules.BuildMoveTargets(
            new Tag(1, "Misc", 0),
            [Styles, Scenes],
            _ => command);

        Assert.Equal(["Scenes", "Styles"], targets.Select(target => target.Name));
        Assert.DoesNotContain(targets, target => target.GroupId is null);
    }

    [Fact]
    public void TagsWithoutAnyGroupHaveNoMoveTargets()
    {
        var targets = TagGroupRules.BuildMoveTargets(new Tag(1, "Misc", 0), null, _ => new RelayCommand(() => { }));

        Assert.Empty(targets);
    }

    [Fact]
    public void TagsOfAMissingGroupAreTreatedAsUngroupedWhenMoving()
    {
        var targets = TagGroupRules.BuildMoveTargets(
            new Tag(1, "Forest", 0, GroupId: 99),
            [Scenes],
            _ => new RelayCommand(() => { }));

        Assert.Equal(["Scenes"], targets.Select(target => target.Name));
    }
}