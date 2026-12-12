using System.IO;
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

    [Fact]
    public async Task DurationSortUsesTheDurationsReadInTheBackground()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        foreach (var name in new[] { "a.mp4", "b.mp4", "c.mp4" })
        {
            workspace.CreateFile(Path.Combine("Library", name), name);
        }

        // The file names sort differently from the durations, so the test cannot pass by accident.
        await store.AddMediaAsync(
        [
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video),
            TestRecords.Library("c.mp4", "c.mp4", kind: MediaKind.Video)
        ]);

        var durations = new Dictionary<string, TimeSpan>(StringComparer.OrdinalIgnoreCase)
        {
            ["a.mp4"] = TimeSpan.FromSeconds(120),
            ["b.mp4"] = TimeSpan.FromSeconds(10),
            ["c.mp4"] = TimeSpan.FromSeconds(60)
        };

        using var indexer = new MetadataIndexer(library, store, new NameDurationMetadataService(durations));
        indexer.Request(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library,
            Folder = string.Empty,
            IncludeSubfolders = false
        });
        await indexer.WaitForIdleAsync().WaitAsync(TimeSpan.FromSeconds(15));

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        browse.SelectedSort = browse.SortOptions.Single(option => option.Field == MediaSortField.Duration);
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(["b.mp4", "c.mp4", "a.mp4"], browse.Items.Select(item => item.FileName));
    }

    [Fact]
    public async Task ChangingTheSortDoesNotQueryOnTheCallingThread()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var records = Enumerable.Range(0, 400)
            .Select(index =>
            {
                var name = $"video{index:D3}.mp4";
                return TestRecords.Library(name, name, kind: MediaKind.Video);
            })
            .ToList();

        await store.AddMediaAsync(records);

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        browse.SelectedSort = browse.SortOptions.Single(option => option.Field == MediaSortField.Duration);

        // The setter is what the sort combo box calls on the UI thread. Filling the list here would
        // mean the whole query ran on that thread, which is what freezes the window on a slow disk.
        Assert.Empty(browse.Items);
        Assert.True(browse.IsLoading);

        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(400, browse.Items.Count);
    }

    [Fact]
    public async Task KeepingTheScrollPositionAnchorsTheListToTheTopItem()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg", sizeBytes: 100),
            TestRecords.Library("b.jpg", "b.jpg", sizeBytes: 300),
            TestRecords.Library("c.jpg", "c.jpg", sizeBytes: 200)
        ]);

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);
        await browse.ReloadAsync(preserveSelection: false);

        browse.SelectedSort = browse.SortOptions.Single(option => option.Field == MediaSortField.Size);
        await browse.ReloadAsync(preserveSelection: false);

        // "a.jpg" is at the top of the viewport; sorting by size descending moves it to the end.
        var anchor = browse.Items[0];
        browse.SetTopItemIndex(0);

        var scrolled = new List<MediaItemViewModel>();
        browse.ScrollToItemRequested += item => scrolled.Add(item);

        browse.IsDescending = true;
        await browse.ReloadAsync(preserveSelection: true, keepScrollPosition: true);

        Assert.Equal(["b.jpg", "c.jpg", "a.jpg"], browse.Items.Select(item => item.FileName));
        Assert.Equal(anchor.Id, Assert.Single(scrolled).Id);
        Assert.NotEqual(0, browse.Items.IndexOf(Assert.Single(scrolled)));

        // A reload that is not a background refresh leaves the scroll position alone.
        scrolled.Clear();
        await browse.ReloadAsync(preserveSelection: true);
        Assert.Empty(scrolled);
    }

    private sealed class NameDurationMetadataService : IMetadataService
    {
        private readonly IReadOnlyDictionary<string, TimeSpan> _durations;

        public NameDurationMetadataService(IReadOnlyDictionary<string, TimeSpan> durations) =>
            _durations = durations;

        public Task<MediaMetadata?> ExtractAsync(
            string filePath,
            MediaKind kind,
            CancellationToken cancellationToken = default)
        {
            var name = Path.GetFileName(filePath);

            return Task.FromResult<MediaMetadata?>(
                _durations.TryGetValue(name, out var duration)
                    ? new MediaMetadata { Duration = duration }
                    : null);
        }
    }
}
