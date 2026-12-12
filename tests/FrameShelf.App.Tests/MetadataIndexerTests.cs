using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class MetadataIndexerTests
{
    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(15);

    [Fact]
    public async Task IndexesEveryVideoOfTheFolderAndStoresItsDuration()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var trip = Path.Combine("Library", "旅行");
        var other = Path.Combine("Library", "其他");

        workspace.CreateFile(Path.Combine(trip, "a.mp4"), "video-a");
        workspace.CreateFile(Path.Combine(trip, "b.jpg"), "image-b");
        workspace.CreateFile(Path.Combine(trip, "c.mp4"), "video-c");
        workspace.CreateFile(Path.Combine(other, "d.mp4"), "video-d");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.mp4"), "a.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行", "c.mp4"), "c.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("其他", "d.mp4"), "d.mp4", kind: MediaKind.Video)
        ]);

        var ids = inserted.ToDictionary(record => record.FileName, record => record.Id);
        var metadata = new FakeMetadataService(path => new MediaMetadata
        {
            Duration = path.EndsWith("a.mp4", StringComparison.OrdinalIgnoreCase)
                ? TimeSpan.FromSeconds(5)
                : TimeSpan.FromSeconds(90)
        });

        using var indexer = new MetadataIndexer(library, store, metadata);
        var progress = new List<MetadataIndexProgress>();
        var finished = new List<MetadataIndexProgress>();

        indexer.Progressed += (_, value) =>
        {
            lock (progress)
            {
                progress.Add(value);
            }
        };

        indexer.Finished += (_, value) =>
        {
            lock (finished)
            {
                finished.Add(value);
            }
        };

        indexer.Request(FolderScope("旅行"));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        // Only videos of the selected folder are analysed; the image and the other folder are left alone.
        Assert.Equal(["a.mp4", "c.mp4"], metadata.Requested);
        Assert.Equal(TimeSpan.FromSeconds(5), (await store.GetMetadataAsync(ids["a.mp4"]))?.Duration);
        Assert.Equal(TimeSpan.FromSeconds(90), (await store.GetMetadataAsync(ids["c.mp4"]))?.Duration);
        Assert.Null(await store.GetMetadataAsync(ids["b.jpg"]));
        Assert.Null(await store.GetMetadataAsync(ids["d.mp4"]));

        Assert.Equal(0, await store.CountVideosWithoutMetadataAsync(FolderScope("旅行")));
        Assert.Equal(1, await store.CountVideosWithoutMetadataAsync(FolderScope("其他")));

        Assert.Equal(2, progress.Count);
        Assert.Equal(new MetadataIndexProgress(2, 1, 1), progress[0]);
        Assert.Equal(new MetadataIndexProgress(2, 2, 2), progress[^1]);
        Assert.Equal([new MetadataIndexProgress(2, 2, 2)], finished);
    }

    [Fact]
    public async Task VideosOfAnotherFolderAreNeverRead()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "b", "b1.mp4"), "b1");
        workspace.CreateFile(Path.Combine("Library", "a", "a1.mp4"), "a1");

        // The video of folder "a" is registered last, so its id is higher than the one of "b".
        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("b", "b1.mp4"), "b1.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("a", "a1.mp4"), "a1.mp4", kind: MediaKind.Video)
        ]);

        var metadata = new FakeMetadataService(_ => new MediaMetadata { Duration = TimeSpan.FromSeconds(2) });
        using var indexer = new MetadataIndexer(library, store, metadata);

        indexer.Request(FolderScope("a"));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        Assert.Equal(["a1.mp4"], metadata.Requested);
        Assert.Equal(1, await store.CountVideosWithoutMetadataAsync(FolderScope("b")));
    }

    [Fact]
    public async Task RequestingAnotherFolderSwitchesTheWalk()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var first = new List<MediaRecord>();

        for (var index = 0; index < 3; index++)
        {
            var name = $"a{index}.mp4";
            workspace.CreateFile(Path.Combine("Library", "a", name), name);
            first.Add(TestRecords.Library(Path.Combine("a", name), name, kind: MediaKind.Video));
        }

        for (var index = 0; index < 2; index++)
        {
            var name = $"b{index}.mp4";
            workspace.CreateFile(Path.Combine("Library", "b", name), name);
        }

        await store.AddMediaAsync(first);

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("b", "b0.mp4"), "b0.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("b", "b1.mp4"), "b1.mp4", kind: MediaKind.Video)
        ]);

        var metadata = new BlockingMetadataService();
        var finished = new List<MetadataIndexProgress>();
        using var indexer = new MetadataIndexer(library, store, metadata);

        indexer.Finished += (_, value) =>
        {
            lock (finished)
            {
                finished.Add(value);
            }
        };

        indexer.Request(FolderScope("a"));
        await metadata.Started.Task.WaitAsync(Timeout);

        indexer.Request(FolderScope("b"));
        metadata.Release();

        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        // The folder that was opened while the run was busy is finished first, and its count is what
        // the progress reports.
        Assert.Equal(0, await store.CountVideosWithoutMetadataAsync(FolderScope("b")));
        Assert.Equal([new MetadataIndexProgress(2, 2, 2)], finished);
    }

    [Fact]
    public async Task StoppingKeepsTheVideosPendingUntilTheFolderIsOpenedAgain()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        for (var index = 0; index < 3; index++)
        {
            var name = $"v{index}.mp4";
            workspace.CreateFile(Path.Combine("Library", name), name);
        }

        await store.AddMediaAsync(
            Enumerable.Range(0, 3)
                .Select(index => TestRecords.Library($"v{index}.mp4", $"v{index}.mp4", kind: MediaKind.Video))
                .ToList());

        var metadata = new BlockingMetadataService();
        using var indexer = new MetadataIndexer(library, store, metadata);

        indexer.Request(FolderScope(string.Empty));
        await metadata.Started.Task.WaitAsync(Timeout);

        indexer.Stop();
        metadata.Release();

        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        // The run was stopped, so the remaining videos are still pending.
        Assert.Equal(3, await store.CountVideosWithoutMetadataAsync(FolderScope(string.Empty)));

        // A later request for the same folder reads them; nothing is lost by stopping.
        indexer.Request(FolderScope(string.Empty));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        Assert.Equal(0, await store.CountVideosWithoutMetadataAsync(FolderScope(string.Empty)));
    }

    [Fact]
    public async Task VideoThatYieldsNothingIsRecordedAndNotReadAgain()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "broken.mp4"), "not really a video");

        var inserted = await store.AddMediaAsync(
            [TestRecords.Library("broken.mp4", "broken.mp4", kind: MediaKind.Video)]);

        var metadata = new FakeMetadataService(_ => null);
        using var indexer = new MetadataIndexer(library, store, metadata);

        indexer.Request(FolderScope(string.Empty));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        Assert.Equal(1, metadata.CallCount);

        // The empty row records the attempt, so the file is not read again on every start.
        Assert.NotNull(await store.GetMetadataAsync(inserted[0].Id));
        Assert.Equal(0, await store.CountVideosWithoutMetadataAsync(FolderScope(string.Empty)));

        indexer.Request(FolderScope(string.Empty));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        Assert.Equal(1, metadata.CallCount);
    }

    [Fact]
    public async Task VideoWithMissingFileStaysPendingWithoutBeingOpened()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync([TestRecords.Library("gone.mp4", "gone.mp4", kind: MediaKind.Video)]);

        var metadata = new FakeMetadataService(_ => new MediaMetadata { Duration = TimeSpan.FromSeconds(1) });
        using var indexer = new MetadataIndexer(library, store, metadata);

        indexer.Request(FolderScope(string.Empty));

        // The run has to end even though the video stays pending; a missing file must not make the
        // indexer walk over the same record forever.
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        Assert.Equal(0, metadata.CallCount);
        Assert.Equal(1, await store.CountVideosWithoutMetadataAsync(FolderScope(string.Empty)));
    }

    [Fact]
    public async Task VideosThatAlreadyHaveMetadataAreNotAnalysed()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "known.mp4"), "known");

        var inserted = await store.AddMediaAsync(
            [TestRecords.Library("known.mp4", "known.mp4", kind: MediaKind.Video)]);

        await store.SaveMetadataAsync(
            inserted[0].Id,
            new MediaMetadata { Duration = TimeSpan.FromMinutes(3) });

        var metadata = new FakeMetadataService(_ => new MediaMetadata { Duration = TimeSpan.FromSeconds(1) });
        using var indexer = new MetadataIndexer(library, store, metadata);

        indexer.Request(FolderScope(string.Empty));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        Assert.Equal(0, metadata.CallCount);
        Assert.Equal(
            TimeSpan.FromMinutes(3),
            (await store.GetMetadataAsync(inserted[0].Id))?.Duration);
    }

    [Fact]
    public async Task RealMediaInfoIsStoredAndSortsTheVideosByDuration()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(
            Path.Combine("Library", "clip.mp4"),
            Convert.FromBase64String(MediaInfoMetadataServiceTests.TinyMp4Base64));
        workspace.CreateFile(Path.Combine("Library", "photo.png"), [1, 2, 3]);

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("clip.mp4", "clip.mp4", kind: MediaKind.Video),
            TestRecords.Library("photo.png", "photo.png")
        ]);

        using var indexer = new MetadataIndexer(library, store, new MediaInfoMetadataService());
        indexer.Request(FolderScope(string.Empty));
        await indexer.WaitForIdleAsync().WaitAsync(Timeout);

        var metadata = await store.GetMetadataAsync(inserted[0].Id);

        Assert.NotNull(metadata);
        Assert.Equal(64, metadata.Width);
        Assert.InRange(metadata.Duration!.Value.TotalSeconds, 0.9, 1.1);
        Assert.Equal(0, await store.CountVideosWithoutMetadataAsync(FolderScope(string.Empty)));

        // The image sorts as zero, so the measured video comes after it.
        var sorted = await store.QueryMediaAsync(new MediaQuery { SortField = MediaSortField.Duration });
        Assert.Equal(["photo.png", "clip.mp4"], sorted.Select(record => record.FileName));
    }

    [Fact]
    public async Task DisposingStopsTheRun()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        for (var index = 0; index < 4; index++)
        {
            var name = $"v{index}.mp4";
            workspace.CreateFile(Path.Combine("Library", name), name);
        }

        await store.AddMediaAsync(
            Enumerable.Range(0, 4)
                .Select(index => TestRecords.Library($"v{index}.mp4", $"v{index}.mp4", kind: MediaKind.Video))
                .ToList());

        var metadata = new BlockingMetadataService();
        var indexer = new MetadataIndexer(library, store, metadata);
        var finished = 0;
        indexer.Finished += (_, _) => Interlocked.Increment(ref finished);

        try
        {
            indexer.Request(FolderScope(string.Empty));
            await metadata.Started.Task.WaitAsync(Timeout);

            indexer.Dispose();
            metadata.Release();

            await indexer.WaitForIdleAsync().WaitAsync(Timeout);
        }
        finally
        {
            indexer.Dispose();
        }

        Assert.Equal(1, Volatile.Read(ref finished));
        Assert.InRange(metadata.CallCount, 1, 4);
    }

    private static MediaQuery FolderScope(string folder) => new()
    {
        LocationKind = MediaLocationKind.Library,
        Folder = folder,
        IncludeSubfolders = false
    };

    private sealed class FakeMetadataService : IMetadataService
    {
        private readonly Func<string, MediaMetadata?> _factory;
        private readonly List<string> _requested = [];
        private readonly object _sync = new();

        public FakeMetadataService(Func<string, MediaMetadata?> factory) => _factory = factory;

        public IReadOnlyList<string> Requested
        {
            get
            {
                lock (_sync)
                {
                    return _requested.ToList();
                }
            }
        }

        public int CallCount
        {
            get
            {
                lock (_sync)
                {
                    return _requested.Count;
                }
            }
        }

        public Task<MediaMetadata?> ExtractAsync(
            string filePath,
            MediaKind kind,
            CancellationToken cancellationToken = default)
        {
            lock (_sync)
            {
                _requested.Add(Path.GetFileName(filePath));
            }

            return Task.FromResult(_factory(filePath));
        }
    }

    /// <summary>Holds the first analysis so that a test can stop or re-target the indexer while it runs.</summary>
    private sealed class BlockingMetadataService : IMetadataService
    {
        private readonly TaskCompletionSource _release =
            new(TaskCreationOptions.RunContinuationsAsynchronously);

        private int _calls;

        public TaskCompletionSource Started { get; } =
            new(TaskCreationOptions.RunContinuationsAsynchronously);

        public int CallCount => Volatile.Read(ref _calls);

        public void Release() => _release.TrySetResult();

        public async Task<MediaMetadata?> ExtractAsync(
            string filePath,
            MediaKind kind,
            CancellationToken cancellationToken = default)
        {
            Interlocked.Increment(ref _calls);
            Started.TrySetResult();
            await _release.Task.ConfigureAwait(false);

            return new MediaMetadata { Duration = TimeSpan.FromSeconds(1) };
        }
    }
}