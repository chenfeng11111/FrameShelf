using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class TagPickerDialogViewModelTests
{
    private static readonly Tag Landscape = new(1, "风景", 3);
    private static readonly Tag People = new(2, "人物", 1);
    private static readonly Tag Animal = new(3, "动物", 0);

    [Fact]
    public void AssignedTagsAreListedAsAppliedAndHiddenByDefault()
    {
        var dialog = CreateDialog([Landscape, People], assigned: [Landscape.Id]);

        var item = Assert.Single(dialog.Items);

        Assert.Equal(People.Id, item.Id);
        Assert.DoesNotContain(dialog.Items, entry => entry.Id == Landscape.Id);
    }

    [Fact]
    public void ShowingAssignedTagsRevealsThemAsCheckedAndNotSelectable()
    {
        var dialog = CreateDialog([Landscape, People], assigned: [Landscape.Id]);

        dialog.ShowAssignedTags = true;

        var assigned = Assert.Single(dialog.Items, item => item.Id == Landscape.Id);

        Assert.True(assigned.IsChecked);
        Assert.False(assigned.IsSelectable);
        Assert.Equal("已添加", assigned.StateText);
        Assert.False(dialog.CanAccept);
    }

    [Fact]
    public void SearchFiltersTagsByName()
    {
        var dialog = CreateDialog([Landscape, People, Animal]);

        dialog.SearchText = "人";

        var item = Assert.Single(dialog.Items);
        Assert.Equal(People.Id, item.Id);
        Assert.True(dialog.HasVisibleItems);
    }

    [Fact]
    public void SearchIsCaseInsensitiveAndIgnoresSurroundingWhitespace()
    {
        var dialog = CreateDialog([new Tag(4, "Landscape", 2), new Tag(5, "Portrait", 1)]);

        dialog.SearchText = "  LAND  ";

        var item = Assert.Single(dialog.Items);
        Assert.Equal("Landscape", item.Name);
    }

    [Fact]
    public void SearchWithNoMatchExplainsTheEmptyList()
    {
        var dialog = CreateDialog([Landscape, People]);

        dialog.SearchText = "不存在";

        Assert.Empty(dialog.Items);
        Assert.False(dialog.HasVisibleItems);
        Assert.Equal("没有匹配的标签。", dialog.EmptyText);
    }

    [Fact]
    public void PartiallyAssignedTagsStaySelectableAndAreMarked()
    {
        var dialog = CreateDialog([Landscape, People], assigned: [], partiallyAssigned: [People.Id]);

        var partial = Assert.Single(dialog.Items, item => item.Id == People.Id);

        Assert.True(partial.IsSelectable);
        Assert.True(partial.IsPartiallyAssigned);
        Assert.False(partial.IsChecked);
        Assert.Equal("部分已添加", partial.StateText);
    }

    [Fact]
    public void AcceptReturnsOnlyTheNewlyCheckedTags()
    {
        var dialog = CreateDialog([Landscape, People, Animal], assigned: [Landscape.Id]);

        dialog.ShowAssignedTags = true;
        Check(dialog, People);
        Check(dialog, Animal);

        Assert.True(dialog.TryAccept());

        Assert.Equal(
            new long[] { People.Id, Animal.Id },
            dialog.Result.Select(tag => tag.Id).Order());
    }

    [Fact]
    public void AcceptFailsWithoutASelection()
    {
        var dialog = CreateDialog([Landscape, People]);

        Assert.False(dialog.CanAccept);
        Assert.False(dialog.TryAccept());
        Assert.Empty(dialog.Result);
        Assert.Contains("至少选择一个", dialog.SummaryText);
    }

    [Fact]
    public void CanAcceptTracksCheckedTagsAndTheSummaryCounts()
    {
        var dialog = CreateDialog([Landscape, People]);

        Assert.Equal("还未选择标签", dialog.SummaryText);

        Check(dialog, People);

        Assert.True(dialog.CanAccept);
        Assert.Equal("已选择 1 个标签", dialog.SummaryText);

        Check(dialog, People, isChecked: false);

        Assert.False(dialog.CanAccept);
        Assert.Equal("还未选择标签", dialog.SummaryText);
    }

    [Fact]
    public void EveryTagBeingAssignedIsExplainedWhenAssignedTagsAreHidden()
    {
        var dialog = CreateDialog([Landscape, People], assigned: [Landscape.Id, People.Id]);

        Assert.Empty(dialog.Items);
        Assert.Equal("所选媒体的标签都已添加。", dialog.EmptyText);
    }

    [Fact]
    public void EmptyLibraryPointsToTheTagManager()
    {
        var dialog = CreateDialog([]);

        Assert.False(dialog.HasVisibleItems);
        Assert.Contains("标签管理", dialog.EmptyText);
    }

    [Fact]
    public void HintMentionsTheNumberOfSelectedMedia()
    {
        Assert.Equal(
            "勾选要添加到所选媒体的标签。",
            CreateDialog([Landscape], mediaCount: 1).HintText);

        Assert.Contains("3 项媒体", CreateDialog([Landscape], mediaCount: 3).HintText);
    }

    private static TagPickerDialogViewModel CreateDialog(
        IReadOnlyList<Tag> tags,
        IReadOnlyCollection<long>? assigned = null,
        IReadOnlyCollection<long>? partiallyAssigned = null,
        int mediaCount = 1) =>
        new(
            tags,
            assigned ?? [],
            partiallyAssigned ?? [],
            mediaCount);

    private static void Check(TagPickerDialogViewModel dialog, Tag tag, bool isChecked = true)
    {
        var item = dialog.Items.Single(entry => entry.Id == tag.Id);
        item.IsChecked = isChecked;
    }
}