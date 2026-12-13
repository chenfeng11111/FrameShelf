using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using SkiaSharp;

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
        var service = new DuplicateScanService(metadata, new NullThumbnailService());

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
        var service = new DuplicateScanService(metadata, new NullThumbnailService());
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

        // Measuring is reported first, the thumbnail pass comes next, the switch to grouping last.
        Assert.Equal(DuplicateScanStage.MeasuringDurations, progress.Values[0].Stage);
        Assert.Equal(
            new DuplicateScanProgress(DuplicateScanStage.MeasuringDurations, 2, 2),
            progress.Values.Last(value => value.Stage == DuplicateScanStage.MeasuringDurations));
        Assert.Contains(progress.Values, value => value.Stage == DuplicateScanStage.ComparingThumbnails);
        Assert.Equal(DuplicateScanStage.Grouping, progress.Values[^1].Stage);

        // No thumbnail service produces an image here, so the pictures stay unknown.
        Assert.Equal(2, result.FingerprintMissingCount);
        Assert.Equal(0, result.FingerprintedCount);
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
        var service = new DuplicateScanService(metadata, new NullThumbnailService());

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

        var service = new DuplicateScanService(new FakeMetadataService(_ => null), new NullThumbnailService());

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
        var service = new DuplicateScanService(metadata, new NullThumbnailService());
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

    [Fact]
    public async Task FingerprintsTheThumbnailsSoThePicturesCanBeCompared()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        foreach (var name in new[] { "a.mp4", "b.mp4", "c.mp4" })
        {
            workspace.CreateFile(Path.Combine("Library", name), name);
        }

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video),
            TestRecords.Library("c.mp4", "c.mp4", kind: MediaKind.Video)
        ]);

        foreach (var record in inserted)
        {
            await SaveDurationAsync(store, record.Id, TimeSpan.FromSeconds(10));
        }

        // a and b show the same picture (a gradient), c shows a different one (a checkerboard).
        var thumbnails = new WritingThumbnailService(Path.Combine(workspace.Path, "thumbs"));
        var service = new DuplicateScanService(
            new FakeMetadataService(_ => null),
            thumbnails);

        var result = await service.ScanAsync(
            library,
            store,
            FolderScope(string.Empty),
            new DuplicateScanOptions(),
            cancellationToken: CancellationToken.None);

        Assert.True(result.ComparedThumbnails);
        Assert.Equal(3, result.FingerprintedCount);
        Assert.Equal(0, result.FingerprintMissingCount);

        // a and b show the same picture (a gradient), c shows a different one (a checkerboard), so the
        // length group is split into the copy pair and the lone different picture.
        Assert.Equal(2, result.Groups.Count);

        var samePicture = result.Groups[0];
        Assert.Equal(DuplicateGroupVisualKind.SamePicture, samePicture.VisualKind);
        Assert.Equal(["a.mp4", "b.mp4"], samePicture.Items.Select(item => item.Record.FileName));

        var lone = result.Groups[1];
        Assert.Equal(DuplicateGroupVisualKind.SinglePicture, lone.VisualKind);
        Assert.Equal("c.mp4", Assert.Single(lone.Items).Record.FileName);

        var hashes = samePicture.Items
            .Concat(lone.Items)
            .ToDictionary(item => item.Record.FileName, item => item.VisualHash);
        Assert.NotNull(hashes["a.mp4"]);
        Assert.NotNull(hashes["b.mp4"]);
        Assert.NotNull(hashes["c.mp4"]);
        Assert.Equal(hashes["a.mp4"], hashes["b.mp4"]);
        Assert.NotEqual(hashes["a.mp4"], hashes["c.mp4"]);
        Assert.True(ThumbnailFingerprint.Distance(hashes["a.mp4"]!.Value, hashes["c.mp4"]!.Value) > 10);
    }

    [Fact]
    public async Task AVideoWithAUniqueLengthNeverNeedsAThumbnail()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        foreach (var name in new[] { "a.mp4", "b.mp4", "unique.mp4" })
        {
            workspace.CreateFile(Path.Combine("Library", name), name);
        }

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video),
            TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video),
            TestRecords.Library("unique.mp4", "unique.mp4", kind: MediaKind.Video)
        ]);

        await SaveDurationAsync(store, inserted[0].Id, TimeSpan.FromSeconds(10));
        await SaveDurationAsync(store, inserted[1].Id, TimeSpan.FromSeconds(10.2));
        await SaveDurationAsync(store, inserted[2].Id, TimeSpan.FromSeconds(60));

        var thumbnails = new WritingThumbnailService(Path.Combine(workspace.Path, "thumbs"));
        var service = new DuplicateScanService(new FakeMetadataService(_ => null), thumbnails);

        var result = await service.ScanAsync(
            library,
            store,
            FolderScope(string.Empty),
            new DuplicateScanOptions(),
            cancellationToken: CancellationToken.None);

        Assert.Equal(["a.mp4", "b.mp4"], thumbnails.Requested);
        Assert.Equal(2, result.FingerprintedCount);

        var group = Assert.Single(result.Groups);
        Assert.All(group.Items, item => Assert.NotNull(item.VisualHash));
    }

    [Fact]
    public async Task PicturesAreNotHashedWhenTheOptionIsOff()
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

        foreach (var record in inserted)
        {
            await SaveDurationAsync(store, record.Id, TimeSpan.FromSeconds(10));
        }

        var thumbnails = new WritingThumbnailService(Path.Combine(workspace.Path, "thumbs"));
        var service = new DuplicateScanService(new FakeMetadataService(_ => null), thumbnails);

        var result = await service.ScanAsync(
            library,
            store,
            FolderScope(string.Empty),
            new DuplicateScanOptions { CompareThumbnails = false },
            cancellationToken: CancellationToken.None);

        Assert.False(result.ComparedThumbnails);
        Assert.Empty(thumbnails.Requested);
        Assert.Equal(0, result.FingerprintedCount);
        Assert.All(Assert.Single(result.Groups).Items, item => Assert.Null(item.VisualHash));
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

    /// <summary>
    /// Produces a thumbnail per record: a gradient for most files and a checkerboard for
    /// <c>c.mp4</c>, so the pictures of two records can be equal and of the third one different.
    /// </summary>
    private sealed class WritingThumbnailService : IThumbnailService
    {
        private readonly string _directory;

        public WritingThumbnailService(string directory)
        {
            _directory = directory;
            Directory.CreateDirectory(directory);
        }

        public List<string> Requested { get; } = [];

        public Task<string?> GetThumbnailAsync(
            Library library,
            MediaRecord record,
            CancellationToken cancellationToken = default)
        {
            Requested.Add(record.FileName);

            var path = Path.Combine(_directory, $"{record.Id}.png");

            if (!File.Exists(path))
            {
                if (string.Equals(record.FileName, "c.mp4", StringComparison.OrdinalIgnoreCase))
                {
                    WriteCheckerboard(path, 160);
                }
                else
                {
                    WriteGradient(path, 240, 135);
                }
            }

            return Task.FromResult<string?>(path);
        }

        public Task EnsureCacheWithinLimitAsync(
            Library library,
            CancellationToken cancellationToken = default) =>
            Task.CompletedTask;

        private static void WriteGradient(string path, int width, int height)
        {
            using var bitmap = new SKBitmap(width, height);
            using var canvas = new SKCanvas(bitmap);

            using var paint = new SKPaint
            {
                Shader = SKShader.CreateLinearGradient(
                    new SKPoint(0, 0),
                    new SKPoint(width, 0),
                    [SKColors.Black, SKColors.White],
                    null,
                    SKShaderTileMode.Clamp)
            };

            canvas.DrawRect(0, 0, width, height, paint);
            SavePng(bitmap, path);
        }

        private static void WriteCheckerboard(string path, int size)
        {
            using var bitmap = new SKBitmap(size, size);
            using var canvas = new SKCanvas(bitmap);

            canvas.Clear(SKColors.Black);

            using var paint = new SKPaint { Color = SKColors.White };
            var cell = Math.Max(1, size / 8);

            for (var y = 0; y < size; y += cell)
            {
                for (var x = 0; x < size; x += cell)
                {
                    if (((x / cell) + (y / cell)) % 2 == 0)
                    {
                        canvas.DrawRect(x, y, cell, cell, paint);
                    }
                }
            }

            SavePng(bitmap, path);
        }

        private static void SavePng(SKBitmap bitmap, string path)
        {
            using var image = SKImage.FromBitmap(bitmap);
            using var data = image.Encode(SKEncodedImageFormat.Png, 100);
            using var stream = File.Create(path);
            data.SaveTo(stream);
        }
    }
}
