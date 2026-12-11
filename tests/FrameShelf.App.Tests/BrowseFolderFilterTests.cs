using System.IO;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class BrowseFolderFilterTests
{
    [Fact]
    public async Task SelectingAFolderShowsOnlyTheMediaStoredDirectlyInIt()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library("root.jpg", "root.jpg"),
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg")
        ]);

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());

        browse.Attach(store, CancellationToken.None);

        browse.SetFolderFilter(MediaLocationKind.Library, "旅行");

        // SetFolderFilter starts a reload in the background; reload once more so the assertion
        // observes the finished query deterministically.
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(["a.jpg"], browse.Items.Select(item => item.FileName));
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
