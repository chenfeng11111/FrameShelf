using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class BrowseSortTests
{
    [Fact]
    public async Task DurationSortPutsNonVideoFilesFirstInAscendingOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = TestRecords.Library("a.jpg", "a.jpg");
        var shortVideo = TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video);
        var longVideo = TestRecords.Library("c.mp4", "c.mp4", kind: MediaKind.Video);

        var inserted = await store.AddMediaAsync([longVideo, image, shortVideo]);
        var ids = inserted.ToDictionary(record => record.FileName, record => record.Id);

        await store.SaveMetadataAsync(
            ids["b.mp4"],
            new MediaMetadata { Duration = TimeSpan.FromSeconds(5) });
        await store.SaveMetadataAsync(
            ids["c.mp4"],
            new MediaMetadata { Duration = TimeSpan.FromSeconds(30) });

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        browse.SelectedSort = browse.SortOptions.Single(option => option.Field == MediaSortField.Duration);

        // Changing the sort starts a reload in the background; reload once more so the assertion
        // observes the finished query deterministically.
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(["a.jpg", "b.mp4", "c.mp4"], browse.Items.Select(item => item.FileName));

        browse.IsDescending = true;
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(["c.mp4", "b.mp4", "a.jpg"], browse.Items.Select(item => item.FileName));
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
