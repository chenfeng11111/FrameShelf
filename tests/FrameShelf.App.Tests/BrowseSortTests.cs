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

    [Fact]
    public async Task EveryShuffleGivesAnotherRandomOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
            Enumerable.Range(1, 40)
                .Select(index => TestRecords.Library($"file{index:D2}.jpg", $"file{index:D2}.jpg"))
                .ToList());

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        // The toolbar button is bound to this command, so exercise the same entry point.
        browse.ShuffleCommand.Execute(null);
        await browse.ReloadAsync(preserveSelection: false);

        Assert.True(browse.IsRandomSort);
        var first = browse.Items.Select(item => item.Id).ToArray();

        browse.Shuffle();
        await browse.ReloadAsync(preserveSelection: true);

        var second = browse.Items.Select(item => item.Id).ToArray();

        browse.Shuffle();
        await browse.ReloadAsync(preserveSelection: true);

        var third = browse.Items.Select(item => item.Id).ToArray();

        // Every card is still shown exactly once; only the order changed.
        Assert.Equal(first.Order(), second.Order());
        Assert.Equal(first.Order(), third.Order());
        Assert.NotEqual(first, second);
        Assert.NotEqual(second, third);
        Assert.NotEqual(first, third);
    }

    [Fact]
    public async Task AReloadKeepsTheRandomOrderOfTheLastShuffle()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
            Enumerable.Range(1, 40)
                .Select(index => TestRecords.Library($"file{index:D2}.jpg", $"file{index:D2}.jpg"))
                .ToList());

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        browse.Shuffle();
        await browse.ReloadAsync(preserveSelection: false);
        var shuffled = browse.Items.Select(item => item.Id).ToArray();

        // Deleting, renaming, assigning a tag or a background refresh reloads the query without
        // asking for a new shuffle; the cards have to stay where the user last saw them.
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(shuffled, browse.Items.Select(item => item.Id));
    }

    [Fact]
    public async Task PickingRandomAgainInTheSortListAlsoReshuffles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
            Enumerable.Range(1, 40)
                .Select(index => TestRecords.Library($"file{index:D2}.jpg", $"file{index:D2}.jpg"))
                .ToList());

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);

        var randomSort = browse.SortOptions.Single(option => option.Field == MediaSortField.Random);
        var fileNameSort = browse.SortOptions.Single(option => option.Field == MediaSortField.FileName);

        browse.SelectedSort = randomSort;
        await browse.ReloadAsync(preserveSelection: true);
        var first = browse.Items.Select(item => item.Id).ToArray();

        // Leave random sorting and come back: that is another explicit choice of a random order.
        browse.SelectedSort = fileNameSort;
        await browse.ReloadAsync(preserveSelection: true);

        browse.SelectedSort = randomSort;
        await browse.ReloadAsync(preserveSelection: true);

        Assert.NotEqual(first, browse.Items.Select(item => item.Id).ToArray());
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
    public async Task KeepingTheScrollPositionFollowsTheCardThatWasOnTop()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
            Enumerable.Range(1, 12)
                .Select(index => TestRecords.Library(
                    $"file{index:D2}.jpg",
                    $"file{index:D2}.jpg",
                    sizeBytes: index * 100))
                .ToList());

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);
        await browse.ReloadAsync(preserveSelection: false);

        browse.SelectedSort = browse.SortOptions.Single(option => option.Field == MediaSortField.Size);
        await browse.ReloadAsync(preserveSelection: false);

        // "file11.jpg" is the first card of the last row here; sorting by size descending moves it
        // up to the second card, which is in the first row.
        browse.SetTopRow(2);
        var rows = new List<int>();
        browse.ScrollToRowRequested += row => rows.Add(row);

        browse.IsDescending = true;
        await browse.ReloadAsync(preserveSelection: true, keepScrollPosition: true);

        Assert.Equal(["file12.jpg", "file11.jpg", "file10.jpg"], browse.Items.Take(3).Select(item => item.FileName));
        Assert.Equal(0, Assert.Single(rows));
    }

    [Fact]
    public async Task AReloadThatOnlyRebuildsTheListKeepsTheTopRow()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // Twelve cards in three rows of five, so the row of the viewport can be something else than
        // the first one.
        await store.AddMediaAsync(
            Enumerable.Range(1, 12)
                .Select(index => TestRecords.Library(
                    $"file{index:D2}.jpg",
                    $"file{index:D2}.jpg",
                    sizeBytes: index * 100))
                .ToList());

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);
        await browse.ReloadAsync(preserveSelection: false);
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(BrowseZoom.DefaultItemsPerRow, browse.ItemsPerRow);
        Assert.Equal(3, browse.Rows.Count);

        browse.SetTopRow(2);

        var rows = new List<int>();
        browse.ScrollToRowRequested += row => rows.Add(row);

        // Deleting or renaming a file ends in a reload like this one; the view has to put the same
        // row back on top, otherwise the list steps forward when it is scrolled near its end.
        await browse.ReloadAsync(preserveSelection: true);

        Assert.Equal(2, Assert.Single(rows));
    }

    [Fact]
    public async Task LosingTheCardOnTopKeepsTheRowOfTheViewport()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
            Enumerable.Range(1, 12)
                .Select(index => TestRecords.Library(
                    $"file{index:D2}.jpg",
                    $"file{index:D2}.jpg",
                    sizeBytes: index * 100))
                .ToList());

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());
        browse.Attach(store, CancellationToken.None);
        await browse.ReloadAsync(preserveSelection: false);
        await browse.ReloadAsync(preserveSelection: true);

        browse.SetTopRow(2);
        var removed = browse.Items[(2 * browse.ItemsPerRow)];
        await store.RemoveMediaAsync([removed.Id]);

        var rows = new List<int>();
        browse.ScrollToRowRequested += row => rows.Add(row);

        // The anchored card is gone, so the viewport stays on the row it was on instead of jumping.
        await browse.ReloadAsync(preserveSelection: true, keepScrollPosition: true);

        Assert.DoesNotContain(browse.Items, item => item.Id == removed.Id);
        Assert.Equal(2, Assert.Single(rows));
        Assert.Equal(inserted.Count - 1, browse.Items.Count);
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
