using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class DuplicateScanServiceTests
{
    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(20);

    [Fact]
    public async Task GroupsVideosOfTheFolderAndCountsWhatItHadToSkip()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        foreach (var name in new[] { "a.mp4", "b.mp4", "c.mp4", "broken.mp4" })
        {
            workspace.CreateFile(Path.Combine("Library", "旅行", name), name);
        }

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.mp4"), "a.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "b.mp4"), "b.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "c.mp4"), "c.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "broken.mp4"), "broken.mp4", kind: MediaKind.Video),
            // Registered but never on disk: it cannot be compared and has to be reported, not read.
            TestRecords.Library(Path.Combine("旅行", "gone.mp4"), "gone.mp4", kind: MediaKind.Video)
        ]);

        var ids = inserted.ToDictionary(record => record.FileName, record => record.Id);

        await SaveDurationAsync(store, ids["a.mp4"], TimeSpan.FromSeconds(10));
        await SaveDurationAsync(store, ids["b.mp4"], TimeSpan.FromSeconds(10.2));
        await SaveDurationAsync(store, ids["c.mp4"], TimeSpan.FromSeconds(60));

        var metadata = new FakeMetadataService(_ => null);
        var service = new DuplicateScanService(metadata);

        var result = await service.ScanAsync(
            library,
            store,
            FolderScope("旅行"),
            new DuplicateScanOptions { ToleranceMs = 1_000 },
            cancellationToken: CancellationToken.None);

        var group = Assert.Single(result.Groups);
        Assert.Equal(["a.mp4", "b.mp4"], group.Items.Select(item => item.Record.FileName));
        Assert.Equal(5, result.VideoCount);
        Assert.Equal(3, result.ComparedCount);
        Assert.Equal(1, result.UnreadableCount);
        Assert.Equal(1, result.MissingCount);

        // The broken file is opened once and recorded; the missing file is not opened at all.
        Assert.Equal(["broken.mp4"], metadata.Requested);
    }

    [Fact]
    public async Task MeasuresDurationsThatWereNeverReadAndStoresThem()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        foreach (var name in new[] { "a.mp4", "b.mp4" })
        {
            workspace.CreateFile(Path.Combine("Library", name), name);
        }

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video)
        ]);

        var metadata = new FakeMetadataService(_ => new MediaMetadata { Duration = TimeSpan.FromSeconds(42) });
        var service = new DuplicateScanService(metadata);
        var progress = new InlineProgress<DuplicateScanProgress>();

        var result = await service.ScanAsync(
            library,
            store,
            FolderScope(string.Empty),
            new DuplicateScanOptions(),
            progress,
            CancellationToken.None);

        var group = Assert.Single(result.Groups);
        Assert.Equal(2, group.Items.Count);
        Assert.Equal(["a.mp4", "b.mp4"], metadata.Requested);
        Assert.Equal(42_000, group.Items[0].DurationMs);
        Assert.Equal(TimeSpan.FromSeconds(42), (await store.GetMetadataAsync(inserted[0].Id))?.Duration);

        // Measuring is reported first, the switch to grouping last.
        Assert.Equal(DuplicateScanStage.MeasuringDurations, progress.Values[0].Stage);
        Assert.Equal(new DuplicateScanProgress(DuplicateScanStage.MeasuringDurations, 2, 2), progress.Values[^2]);
        Assert.Equal(DuplicateScanStage.Grouping, progress.Values[^1].Stage);
    }

    [Fact]
    public async Task DoesNotReadVideosThatAlreadyHaveADurationOrLieOutsideTheScope()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "inside.mp4"), "inside");
        workspace.CreateFile(Path.Combine("Library", "其他", "outside.mp4"), "outside");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "inside.mp4"), "inside.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("其他", "outside.mp4"), "outside.mp4", kind: MediaKind.Video)
        ]);

        await SaveDurationAsync(store, inserted[0].Id, TimeSpan.FromSeconds(30));

        var metadata = new FakeMetadataService(_ => new MediaMetadata { Duration = TimeSpan.FromSeconds(30) });
        var service = new DuplicateScanService(metadata);

        var result = await service.ScanAsync(
            library,
            store,
            FolderScope("旅行"),
            new DuplicateScanOptions(),
            cancellationToken: CancellationToken.None);

        Assert.Empty(result.Groups);
        Assert.Equal(0, metadata.CallCount);
        Assert.Equal(1, result.ComparedCount);
    }

    [Fact]
    public async Task SubfoldersOnlyTakePartWhenAskedFor()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "top.mp4"), "top");
        workspace.CreateFile(Path.Combine("Library", "旅行", "2024", "deep.mp4"), "deep");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "top.mp4"), "top.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("旅行", "2024", "deep.mp4"), "deep.mp4", kind: MediaKind.Video)
        ]);

        await SaveDurationAsync(store, inserted[0].Id, TimeSpan.FromSeconds(10));
        await SaveDurationAsync(store, inserted[1].Id, TimeSpan.FromSeconds(10.1));

        var service = new DuplicateScanService(new FakeMetadataService(_ => null));

        var flat = await service.ScanAsync(
            library,
            store,
            FolderScope("旅行", includeSubfolders: false),
            new DuplicateScanOptions(),
            cancellationToken: CancellationToken.None);

        Assert.Empty(flat.Groups);
        Assert.Equal(1, flat.ComparedCount);

        var recursive = await service.ScanAsync(
            library,
            store,
            FolderScope("旅行", includeSubfolders: true),
            new DuplicateScanOptions { IncludeSubfolders = true },
            cancellationToken: CancellationToken.None);

        var group = Assert.Single(recursive.Groups);
        Assert.Equal(["top.mp4", "deep.mp4"], group.Items.Select(item => item.Record.FileName));
        Assert.True(recursive.IncludeSubfolders);
    }

    [Fact]
    public async Task CancellingStopsTheScan()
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
        var service = new DuplicateScanService(metadata);
        using var cancellation = new CancellationTokenSource();

        var scan = service.ScanAsync(
            library,
            store,
            FolderScope(string.Empty),
            new DuplicateScanOptions(),
            cancellationToken: cancellation.Token);

        await metadata.Started.Task.WaitAsync(Timeout);
        cancellation.Cancel();
        metadata.Release();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => scan.WaitAsync(Timeout));
    }

    private static Task SaveDurationAsync(ILibraryStore store, long mediaId, TimeSpan duration) =>
        store.SaveMetadataAsync(mediaId, new MediaMetadata { Duration = duration });

    private static MediaQuery FolderScope(string folder, bool includeSubfolders = false) => new()
    {
        LocationKind = MediaLocationKind.Library,
        Folder = folder,
        IncludeSubfolders = includeSubfolders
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

        public int CallCount => Requested.Count;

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

    /// <summary>Holds the first analysis so that a test can cancel the scan while it runs.</summary>
    private sealed class BlockingMetadataService : IMetadataService
    {
        private readonly TaskCompletionSource _release =
            new(TaskCreationOptions.RunContinuationsAsynchronously);

        public TaskCompletionSource Started { get; } =
            new(TaskCreationOptions.RunContinuationsAsynchronously);

        public void Release() => _release.TrySetResult();

        public async Task<MediaMetadata?> ExtractAsync(
            string filePath,
            MediaKind kind,
            CancellationToken cancellationToken = default)
        {
            Started.TrySetResult();
            await _release.Task.ConfigureAwait(false);

            return new MediaMetadata { Duration = TimeSpan.FromSeconds(1) };
        }
    }
}
