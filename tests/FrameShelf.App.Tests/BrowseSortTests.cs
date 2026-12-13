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

        // 更改排序会在后台启动一次重新加载；再加载一次，让断言
        // 确定性地观察到已完成的查询结果。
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

        // 工具栏按钮绑定到这个命令，因此这里走同一个入口。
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

        // 每张卡片仍然只出现一次；只是顺序变了。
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

        // 删除、重命名、打标签或后台刷新都会重新加载查询，但不会请求新的随机排序；
        // 卡片必须停留在用户最后看到的位置。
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

        // 离开随机排序再回来：这算作又一次明确选择了随机顺序。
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

        // 文件名的排序与时长排序不同，因此测试不会偶然通过。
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

        // setter 是排序下拉框在 UI 线程上调用的地方。如果在这里就把列表填好，
        // 就意味着整个查询都在该线程上运行，而这正是慢速磁盘上窗口卡死的原因。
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

        // 这里的「file11.jpg」是最后一行的第一张卡片；按大小降序排序后，
        // 它会前移到第一行的第二张卡片。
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

        // 十二张卡片分三行、每行五张，这样视口所在的行可以不是
        // 第一行。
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

        // 删除或重命名文件最终都会触发这样一次重新加载；视图必须把同一行
        // 放回顶部，否则在滚动到接近末尾时列表会向前跳动。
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

        // 作为锚点的卡片已不存在，因此视口保持在原来的行上，而不是发生跳动。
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
