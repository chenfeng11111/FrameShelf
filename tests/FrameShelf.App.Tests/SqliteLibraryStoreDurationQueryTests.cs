using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

/// <summary>Tests of <see cref="ILibraryStore.QueryVideoDurationsAsync"/>, the read behind the duplicate scan.</summary>
public sealed class SqliteLibraryStoreDurationQueryTests
{
    [Fact]
    public async Task ReturnsVideosOfTheFolderWithDurationAndResolutionInLengthOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "long.mp4"), "long.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "short.mp4"), "short.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "photo.jpg"), "photo.jpg"),
            TestRecords.Library(Path.Combine("其他", "elsewhere.mp4"), "elsewhere.mp4", kind: MediaKind.Video)
        ]);

        var ids = inserted.ToDictionary(record => record.FileName, record => record.Id);

        await store.SaveMetadataAsync(ids["long.mp4"], new MediaMetadata
        {
            Duration = TimeSpan.FromSeconds(90),
            Width = 1920,
            Height = 1080
        });

        await store.SaveMetadataAsync(ids["short.mp4"], new MediaMetadata
        {
            Duration = TimeSpan.FromSeconds(12),
            Width = 1280,
            Height = 720
        });

        var entries = await store.QueryVideoDurationsAsync(FolderScope("旅行"));

        Assert.Equal(["short.mp4", "long.mp4"], entries.Select(entry => entry.Record.FileName));
        Assert.Equal(12_000, entries[0].DurationMs);
        Assert.Equal(1280, entries[0].Width);
        Assert.Equal(720, entries[0].Height);
        Assert.Equal(90_000, entries[1].DurationMs);
        Assert.Equal(1920, entries[1].Width);
    }

    [Fact]
    public async Task VideoWithoutMetadataComesBackWithZeroDuration()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
            [TestRecords.Library("unknown.mp4", "unknown.mp4", kind: MediaKind.Video)]);

        var entry = Assert.Single(await store.QueryVideoDurationsAsync(FolderScope(string.Empty)));

        Assert.Equal(0, entry.DurationMs);
        Assert.Null(entry.Width);
        Assert.Null(entry.Height);
    }

    [Fact]
    public async Task SubfoldersOnlyTakePartWhenTheScopeAsksForThem()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "top.mp4"), "top.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "2024", "deep.mp4"), "deep.mp4", kind: MediaKind.Video)
        ]);

        var exact = await store.QueryVideoDurationsAsync(FolderScope("旅行", includeSubfolders: false));
        var recursive = await store.QueryVideoDurationsAsync(FolderScope("旅行", includeSubfolders: true));

        Assert.Equal(["top.mp4"], exact.Select(entry => entry.Record.FileName));
        Assert.Equal(["deep.mp4", "top.mp4"], recursive.Select(entry => entry.Record.FileName));
    }

    private static MediaQuery FolderScope(string folder, bool includeSubfolders = false) => new()
    {
        LocationKind = MediaLocationKind.Library,
        Folder = folder,
        IncludeSubfolders = includeSubfolders
    };
}
