using FrameShelf.App.Models;
using FrameShelf.App.Services;
using Microsoft.Data.Sqlite;

namespace FrameShelf.App.Tests;

public sealed class MediaMarkerStoreTests
{
    [Fact]
    public async Task AVideoKeepsMultipleMarkersInPositionOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video)
        ]);

        var video = records[0];
        var other = records[1];

        await store.AddMarkerAsync(video.Id, 30_000, "结尾");
        await store.AddMarkerAsync(video.Id, 5_000, "开场");
        await store.AddMarkerAsync(video.Id, 12_000, null);
        await store.AddMarkerAsync(other.Id, 1_000, "另一个视频的标记");

        var markers = await store.GetMarkersAsync(video.Id);

        Assert.Equal([5_000L, 12_000L, 30_000L], markers.Select(marker => marker.PositionMs));
        Assert.Equal("开场", markers[0].Note);
        Assert.Equal(string.Empty, markers[1].Note);
        Assert.Equal("结尾", markers[2].Note);
        Assert.All(markers, marker => Assert.Equal(video.Id, marker.MediaId));
        Assert.All(markers, marker => Assert.True(marker.Id > 0));
        Assert.Single(await store.GetMarkersAsync(other.Id));
    }

    [Fact]
    public async Task MarkersAllowTheSamePositionMoreThanOnce()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        await store.AddMarkerAsync(video.Id, 8_000, "同一个位置的第一个标记");
        await store.AddMarkerAsync(video.Id, 8_000, "同一个位置的第二个标记");

        var markers = await store.GetMarkersAsync(video.Id);

        Assert.Equal(2, markers.Count);
        Assert.NotEqual(markers[0].Id, markers[1].Id);
    }

    [Fact]
    public async Task MarkerNotesAreTrimmedAndLimited()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        var trimmed = await store.AddMarkerAsync(video.Id, 1_000, "  打斗开始  ");
        Assert.Equal("打斗开始", trimmed.Note);

        var tooLong = new string('长', MediaMarker.MaxNoteLength + 20);
        var limited = await store.AddMarkerAsync(video.Id, 2_000, tooLong);
        Assert.Equal(MediaMarker.MaxNoteLength, limited.Note.Length);
    }

    [Fact]
    public async Task UpdatingANoteKeepsThePositionAndOtherMarkers()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        var first = await store.AddMarkerAsync(video.Id, 4_000, "旧备注");
        var second = await store.AddMarkerAsync(video.Id, 9_000, "不要改我");

        await store.UpdateMarkerNoteAsync(first.Id, "  新备注  ");

        var markers = await store.GetMarkersAsync(video.Id);

        Assert.Equal(2, markers.Count);
        Assert.Equal(4_000, markers[0].PositionMs);
        Assert.Equal("新备注", markers[0].Note);
        Assert.Equal("不要改我", markers[1].Note);

        await store.UpdateMarkerNoteAsync(first.Id, null);
        var reloaded = await store.GetMarkersAsync(video.Id);
        Assert.Equal(string.Empty, Assert.Single(reloaded, marker => marker.Id == first.Id).Note);

        Assert.Equal(9_000, second.PositionMs);
    }

    [Fact]
    public async Task RemovingOneMarkerKeepsTheOthers()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        var first = await store.AddMarkerAsync(video.Id, 4_000, "一");
        var second = await store.AddMarkerAsync(video.Id, 9_000, "二");
        var third = await store.AddMarkerAsync(video.Id, 14_000, "三");

        await store.RemoveMarkerAsync(second.Id);

        var markers = await store.GetMarkersAsync(video.Id);

        Assert.Equal([first.Id, third.Id], markers.Select(marker => marker.Id));
    }

    [Fact]
    public async Task MarkersAreDeletedTogetherWithTheirMedia()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        await store.AddMarkerAsync(video.Id, 4_000, "一");
        await store.AddMarkerAsync(video.Id, 9_000, "二");

        await store.RemoveMediaAsync([video.Id]);

        Assert.Empty(await store.GetMarkersAsync(video.Id));
    }

    [Fact]
    public async Task NegativeMarkerPositionsAreRejected()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video)]));

        await Assert.ThrowsAsync<ArgumentOutOfRangeException>(
            () => store.AddMarkerAsync(video.Id, -1, "越界"));
    }

    [Fact]
    public async Task MarkersNeedAnExistingMediaItem()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await Assert.ThrowsAsync<SqliteException>(
            () => store.AddMarkerAsync(9_999, 1_000, "没有这个媒体"));
    }
}
