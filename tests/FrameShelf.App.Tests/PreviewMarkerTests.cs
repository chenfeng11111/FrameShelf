using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class PreviewMarkerTests
{
    [Fact]
    public async Task EveryMarkerOfTheVideoIsLoadedInPositionOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        await store.AddMarkerAsync(video.Id, 30_000, "结尾");
        await store.AddMarkerAsync(video.Id, 3_000, "开场");
        await store.AddMarkerAsync(video.Id, 9_000, null);

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);

        await preview.LoadMarkersAsync(video.Id);

        Assert.True(preview.HasMarkers);
        Assert.Equal(
            [3_000L, 9_000L, 30_000L],
            preview.Markers.Select(marker => marker.PositionMs));
        Assert.Equal("开场", preview.Markers[0].Note);
        Assert.True(preview.Markers[0].HasNote);
        Assert.False(preview.Markers[1].HasNote);
        Assert.Equal("00:03", preview.Markers[0].TimeText);
        Assert.Equal("00:30", preview.Markers[2].TimeText);
    }

    [Fact]
    public async Task TheShownVideoListsItsOwnMarkersOnly()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video)
        ]);

        await store.AddMarkerAsync(records[0].Id, 4_000, "视频 A");
        await store.AddMarkerAsync(records[1].Id, 7_000, "视频 B");

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);

        preview.Show(library, records[0]);
        await preview.LoadMarkersAsync(records[0].Id);
        Assert.Equal("视频 A", Assert.Single(preview.Markers).Note);

        preview.Show(library, records[1]);
        await preview.LoadMarkersAsync(records[1].Id);
        Assert.Equal("视频 B", Assert.Single(preview.Markers).Note);
        Assert.Equal(7_000, preview.Markers[0].PositionMs);
    }

    [Fact]
    public async Task AddingMarkersKeepsThemOrderedAndPersisted()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);
        await preview.LoadMarkersAsync(video.Id);

        var statuses = new List<string>();
        preview.StatusRequested += message => statuses.Add(message);

        var late = await preview.AddMarkerAtAsync(20_000, "后加的");
        var early = await preview.AddMarkerAtAsync(5_000, "先加的");

        Assert.NotNull(late);
        Assert.NotNull(early);
        Assert.Equal([5_000L, 20_000L], preview.Markers.Select(marker => marker.PositionMs));
        Assert.Equal("先加的", preview.Markers[0].Note);

        var stored = await store.GetMarkersAsync(video.Id);
        Assert.Equal(2, stored.Count);
        Assert.Contains(statuses, message => message.Contains("00:05", StringComparison.Ordinal));
    }

    [Fact]
    public async Task EditingANoteLeavesTheOtherMarkersAlone()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);
        await preview.LoadMarkersAsync(video.Id);

        var first = (await preview.AddMarkerAtAsync(4_000, "旧备注"))!;
        var second = (await preview.AddMarkerAtAsync(9_000, "不要改我"))!;

        Assert.True(await preview.UpdateMarkerNoteAsync(first, "  新备注  "));
        Assert.Equal("新备注", first.Note);
        Assert.Equal("不要改我", second.Note);

        var stored = await store.GetMarkersAsync(video.Id);
        Assert.Equal(["新备注", "不要改我"], stored.Select(marker => marker.Note));
    }

    [Fact]
    public async Task ClearingANoteKeepsTheMarker()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);
        await preview.LoadMarkersAsync(video.Id);

        var marker = (await preview.AddMarkerAtAsync(4_000, "备忘"))!;

        Assert.True(await preview.UpdateMarkerNoteAsync(marker, null));
        Assert.Equal(string.Empty, marker.Note);
        Assert.False(marker.HasNote);
        Assert.Single(preview.Markers);

        var stored = Assert.Single(await store.GetMarkersAsync(video.Id));
        Assert.Equal(4_000, stored.PositionMs);
        Assert.Equal(string.Empty, stored.Note);
    }

    [Fact]
    public async Task DeletingOneMarkerKeepsTheOthers()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);
        await preview.LoadMarkersAsync(video.Id);

        var first = (await preview.AddMarkerAtAsync(4_000, "一"))!;
        var second = (await preview.AddMarkerAtAsync(9_000, "二"))!;
        var third = (await preview.AddMarkerAtAsync(14_000, "三"))!;

        Assert.True(await preview.DeleteMarkerAsync(second));

        Assert.Equal([first.Id, third.Id], preview.Markers.Select(marker => marker.Id));
        Assert.Equal([first.Id, third.Id], (await store.GetMarkersAsync(video.Id)).Select(marker => marker.Id));
    }

    [Fact]
    public async Task MarkersAreOnlyOfferedForVideos()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video)
        ]);

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);

        preview.Show(library, records[0]);
        Assert.False(preview.ShowMarkers);

        preview.Show(library, records[1]);
        Assert.True(preview.ShowMarkers);
    }

    [Fact]
    public async Task JumpingWithoutAPlayerIsReportedAndHarmless()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);
        await preview.LoadMarkersAsync(video.Id);
        var marker = (await preview.AddMarkerAtAsync(4_000, "标记"))!;

        var statuses = new List<string>();
        preview.StatusRequested += message => statuses.Add(message);

        preview.JumpToMarkerCommand.Execute(marker);

        Assert.Contains(statuses, message => message.Contains("无法跳转", StringComparison.Ordinal));
    }

    [Fact]
    public async Task AttachingNoStoreLeavesTheMarkerListEmpty()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        await store.AddMarkerAsync(video.Id, 4_000, "库里的标记");

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(null);

        await preview.LoadMarkersAsync(video.Id);

        Assert.False(preview.HasMarkers);
        Assert.Empty(preview.Markers);
    }
}