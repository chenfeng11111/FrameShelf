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

        // Two records whose files are not on disk: both have to be checked in this session.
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

        // One report before the first chunk and one after it; the total is the number of files that
        // were not checked yet, not the number of cards on screen.
        Assert.Equal([(0, 2), (2, 2)], reports);

        Assert.All(browse.Items, item => Assert.True(item.IsMissing));

        // The answer is remembered for the session: a later query does not check the same files again.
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