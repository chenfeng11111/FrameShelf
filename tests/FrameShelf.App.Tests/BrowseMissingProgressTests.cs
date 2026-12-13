using System.IO;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class BrowseMissingProgressTests
{
    [Fact]
    public async Task ReloadReportsTheMissingFileCheckWhenTheCallerAsksForIt()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // 两条记录对应的文件不在磁盘上：本次会话中必须检查它们两个。
        await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.jpg", "b.jpg")
        ]);

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        var reports = new List<(int Completed, int Total)>();

        await browse.ReloadAsync(
            preserveSelection: false,
            missingProgress: (completed, total) => reports.Add((completed, total)));

        // 第一块之前报告一次，之后报告一次；总数是尚未检查的文件数，
        // 而不是屏幕上的卡片数。
        Assert.Equal([(0, 2), (2, 2)], reports);

        Assert.All(browse.Items, item => Assert.True(item.IsMissing));

        // 结果会在本次会话中记住：之后的查询不会再次检查同样的文件。
        var secondRun = new List<(int Completed, int Total)>();

        await browse.ReloadAsync(
            preserveSelection: false,
            missingProgress: (completed, total) => secondRun.Add((completed, total)));

        Assert.Empty(secondRun);
    }

    private sealed class FakeSettings : IAppSettingsService
    {
        public AppSettings Current { get; } = new();

        public void Load()
        {
        }

        public void Save()
        {
        }

        public void AddRecentLibrary(Library library)
        {
        }

        public void RemoveRecentLibrary(string rootPath)
        {
        }
    }
}