using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class DuplicateVideosDialogViewModelTests
{
    [Fact]
    public async Task ShowsTheGroupsAndPreviewsTheFirstRow()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "original.mp4", 10_000, size: 900),
            Candidate(2, "copy.mp4", 10_200, size: 500),
            Candidate(3, "other.mp4", 60_000));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        var group = Assert.Single(viewModel.Groups);
        Assert.Equal(2, group.Items.Count);
        Assert.Equal(["original.mp4", "copy.mp4"], group.Items.Select(item => item.FileName));
        Assert.Equal("最大差 0.2 秒", group.DetailText);

        // The suggested copy stays unchecked, the other one is checked for removal.
        Assert.False(group.Items[0].IsChecked);
        Assert.True(group.Items[0].IsSuggestedKeep);
        Assert.True(group.Items[1].IsChecked);

        // No thumbnails are involved here: the picture is unknown and the duration decides.
        Assert.Null(group.Items[1].ImageSimilarityPercent);
        Assert.Equal("画面未知", group.Items[1].ImageSimilarityText);

        Assert.Same(group.Items[0], viewModel.CurrentItem);
        Assert.Equal("original.mp4", viewModel.Preview.Title);
        Assert.Equal("已选 1 项 · 可释放约 500 B", viewModel.SelectionText);
        Assert.True(viewModel.CanRemoveSelection);
    }

    [Fact]
    public async Task ChangingTheToleranceRegroupsWithoutReadingAgain()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_600));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.Single(viewModel.Groups);

        // Strict tolerance: 0.6 s apart is no match any more.
        viewModel.SelectedTolerance = viewModel.ToleranceOptions[0];

        Assert.Empty(viewModel.Groups);
        Assert.False(viewModel.HasGroups);
        Assert.Equal(1, fixture.Scan.CallCount);
        Assert.False(string.IsNullOrWhiteSpace(viewModel.EmptyMessage));
    }

    [Fact]
    public async Task TogglingSubfoldersRunsANewScanWithTheNewScope()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.False(fixture.Scan.LastScope!.IncludeSubfolders);

        viewModel.IncludeSubfolders = true;
        await viewModel.WaitForScanAsync();

        Assert.Equal(2, fixture.Scan.CallCount);
        Assert.True(fixture.Scan.LastScope!.IncludeSubfolders);
        Assert.EndsWith("（含子文件夹）", viewModel.ScopeText);
    }

    [Fact]
    public async Task SelectingARowMovesThePreviewToIt()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        var group = Assert.Single(viewModel.Groups);
        viewModel.SelectItem(group.Items[1]);

        Assert.True(group.Items[1].IsCurrent);
        Assert.False(group.Items[0].IsCurrent);
        Assert.Equal("b.mp4", viewModel.Preview.Title);

        Assert.True(viewModel.MoveSelection(-1));
        Assert.Equal("a.mp4", viewModel.Preview.Title);
    }

    [Fact]
    public async Task RemovingReturnsTheCheckedCopies()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "keep.mp4", 10_000, size: 900),
            Candidate(2, "copy.mp4", 10_100, size: 400));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        var closed = 0;
        viewModel.CloseRequested += () => closed++;
        viewModel.RemoveSelectedCommand.Execute(null);

        Assert.Equal(1, closed);
        Assert.Equal(["copy.mp4"], viewModel.Result!.Remove.Select(record => record.FileName));
        Assert.Null(viewModel.Result.Reveal);
    }

    [Fact]
    public async Task RevealingReturnsTheCurrentVideoWithoutRemovingAnything()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        viewModel.SelectItem(viewModel.Groups[0].Items[1]);
        viewModel.RevealCommand.Execute(null);

        Assert.Empty(viewModel.Result!.Remove);
        Assert.Equal("b.mp4", viewModel.Result.Reveal!.FileName);
    }

    [Fact]
    public async Task AFolderWithoutMatchesExplainsWhy()
    {
        using var fixture = await Fixture.CreateWithComparedAsync(
            1,
            Candidate(1, "only.mp4", 10_000));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.False(viewModel.HasGroups);
        Assert.Equal("只有 1 个视频有可用时长，没有可比对的对象。", viewModel.EmptyMessage);
        Assert.Null(viewModel.CurrentItem);
    }

    [Fact]
    public async Task ThumbnailsAreAskedForOnlyOncePerRow()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        var item = viewModel.Groups[0].Items[0];
        await viewModel.LoadThumbnailAsync(item);
        await viewModel.LoadThumbnailAsync(item);

        Assert.Equal(1, fixture.Thumbnails.CallCount);

        // No thumbnail can be produced for these records, so the placeholder stays and never throws.
        Assert.False(item.HasThumbnail);
    }

    [Fact]
    public async Task CopiesWithADifferentPictureAreLeftUnchecked()
    {
        const ulong samePicture = 0UL;
        const ulong otherPicture = ulong.MaxValue;

        var candidates = new[]
        {
            Candidate(1, "keep.mp4", 10_000, size: 900, hash: samePicture),
            Candidate(2, "copy.mp4", 10_100, size: 500, hash: samePicture),
            Candidate(3, "other-scene.mp4", 10_200, size: 400, hash: otherPicture)
        };

        using var fixture = await Fixture.CreateAsync(candidates);
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        // The length group is split by picture: the copy pair and the lone different clip.
        Assert.Equal(2, viewModel.Groups.Count);

        var pair = viewModel.Groups[0];
        var lone = viewModel.Groups[1];

        Assert.Equal(DuplicateGroupVisualKind.SamePicture, pair.VisualKind);
        Assert.Contains("画面一致", pair.DetailText);

        var keep = pair.Items.Single(item => item.IsSuggestedKeep);
        var copy = pair.Items.Single(item => item.FileName == "copy.mp4");

        Assert.Equal(100, copy.ImageSimilarityPercent);
        Assert.Equal("画面 100% 相似", copy.ImageSimilarityText);
        Assert.True(copy.IsChecked);
        Assert.False(keep.IsChecked);

        Assert.Equal(DuplicateGroupVisualKind.SinglePicture, lone.VisualKind);
        Assert.Contains("未找到重复", lone.DetailText);

        var other = Assert.Single(lone.Items);
        Assert.True(other.IsAlone);
        Assert.Equal("画面与同长度的视频不同", other.ImageSimilarityText);
        Assert.Equal("无重复", other.RelativeSizeText);
        Assert.False(other.IsChecked);

        Assert.Contains("疑似重复 1 组", viewModel.SummaryText);
        Assert.Contains("画面不同 1 个", viewModel.SummaryText);
        Assert.Equal("已选 1 项 · 可释放约 500 B", viewModel.SelectionText);
    }

    [Fact]
    public async Task TogglingThePictureComparisonRunsANewScan()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.True(fixture.Scan.LastOptions!.CompareThumbnails);

        viewModel.CompareThumbnails = false;
        await viewModel.WaitForScanAsync();

        Assert.Equal(2, fixture.Scan.CallCount);
        Assert.False(fixture.Scan.LastOptions!.CompareThumbnails);
    }

    [Fact]
    public async Task ResultsStayHiddenUntilEveryDurationHasBeenCollected()
    {
        var candidates = new[]
        {
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100)
        };

        using var fixture = await Fixture.CreateAsync(candidates);
        var result = Fixture.BuildResult(candidates.Length, candidates);
        fixture.Scan.Pending = new TaskCompletionSource<DuplicateScanResult>(
            TaskCreationOptions.RunContinuationsAsynchronously);

        using var viewModel = fixture.CreateViewModel();

        // The window exists, but the comparison hasn't started: no groups, no preview, no selection.
        Assert.True(viewModel.IsScanning);
        Assert.False(viewModel.HasGroups);
        Assert.Empty(viewModel.Groups);
        Assert.Null(viewModel.CurrentItem);
        Assert.False(viewModel.CanRemoveSelection);

        fixture.Scan.Pending.SetResult(result);
        await viewModel.WaitForScanAsync();

        Assert.False(viewModel.IsScanning);
        Assert.Single(viewModel.Groups);
        Assert.NotNull(viewModel.CurrentItem);
    }

    [Fact]
    public async Task RescanningClearsThePreviousGroupsWhileTheDurationsAreCollected()
    {
        var candidates = new[]
        {
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100)
        };

        using var fixture = await Fixture.CreateAsync(candidates);
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.Single(viewModel.Groups);

        fixture.Scan.Pending = new TaskCompletionSource<DuplicateScanResult>(
            TaskCreationOptions.RunContinuationsAsynchronously);

        viewModel.RescanCommand.Execute(null);

        // The new collection pass runs without the result of the previous one on screen.
        Assert.True(viewModel.IsScanning);
        Assert.Empty(viewModel.Groups);
        Assert.Null(viewModel.CurrentItem);

        fixture.Scan.Pending.SetResult(Fixture.BuildResult(candidates.Length, candidates));
        await viewModel.WaitForScanAsync();

        Assert.Single(viewModel.Groups);
    }

    [Fact]
    public async Task ThePreviewPanelHidesTheMarkerStrip()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.False(viewModel.Preview.MarkerEditingEnabled);
        Assert.False(viewModel.Preview.ShowMarkers);
    }

    [Fact]
    public async Task AFailedScanIsReportedInsteadOfAnEmptyWindow()
    {
        using var fixture = await Fixture.CreateWithComparedAsync(0);

        fixture.Scan.Handler = (_, _, _) => throw new InvalidOperationException("数据库损坏");

        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.False(viewModel.IsScanning);
        Assert.False(viewModel.HasGroups);
        Assert.Contains("查重失败", viewModel.EmptyMessage);
        Assert.Contains("数据库损坏", viewModel.DetailText);
    }

    private static DuplicateCandidate Candidate(
        long id,
        string fileName,
        long durationMs,
        long size = 100,
        ulong? hash = null) => new()
    {
        Record = TestRecords.Library(
            Path.Combine("旅行", fileName),
            fileName,
            sizeBytes: size,
            kind: MediaKind.Video,
            id: id),
        DurationMs = durationMs,
        VisualHash = hash
    };

    private sealed class Fixture : IDisposable
    {
        private Fixture(
            TempDirectory workspace,
            Library library,
            ILibraryStore store,
            FakeScanService scan,
            CountingThumbnailService thumbnails)
        {
            Workspace = workspace;
            Library = library;
            Store = store;
            Scan = scan;
            Thumbnails = thumbnails;
        }

        public TempDirectory Workspace { get; }

        public Library Library { get; }

        public ILibraryStore Store { get; }

        public FakeScanService Scan { get; }

        public CountingThumbnailService Thumbnails { get; }

        public static async Task<Fixture> CreateAsync(
            params DuplicateCandidate[] candidates) =>
            await CreateWithComparedAsync(candidates.Length, candidates);

        public static async Task<Fixture> CreateWithComparedAsync(
            int comparedCount,
            params DuplicateCandidate[] candidates)
        {
            var workspace = new TempDirectory();
            var library = await TestLibrary.CreateAsync(workspace);
            var store = await TestLibrary.OpenStoreAsync(library);

            var scan = new FakeScanService
            {
                Handler = (_, _, _) => BuildResult(comparedCount, candidates)
            };

            return new Fixture(workspace, library, store, scan, new CountingThumbnailService());
        }

        /// <summary>The result a fake scan returns for the given candidates.</summary>
        public static DuplicateScanResult BuildResult(int comparedCount, params DuplicateCandidate[] candidates)
        {
            var fingerprinted = candidates.Count(candidate => candidate.VisualHash is not null);

            return new DuplicateScanResult
            {
                Groups = DuplicateScanRules.GroupByDuration(candidates, 1_000),
                Candidates = candidates,
                VideoCount = candidates.Length,
                ComparedCount = comparedCount,
                UnreadableCount = Math.Max(0, candidates.Length - comparedCount),
                MissingCount = 0,
                FingerprintedCount = fingerprinted,
                FingerprintMissingCount = candidates.Length - fingerprinted,
                ComparedThumbnails = fingerprinted > 0,
                ToleranceMs = 1_000
            };
        }

        public DuplicateVideosDialogViewModel CreateViewModel() => new(
            Library,
            Path.Combine("旅行"),
            Store,
            Scan,
            Thumbnails,
            new PreviewViewModel(Thumbnails),
            CancellationToken.None);

        public void Dispose()
        {
            Store.Dispose();
            Workspace.Dispose();
        }
    }

    private sealed class FakeScanService : IDuplicateScanService
    {
        public Func<MediaQuery, DuplicateScanOptions, CancellationToken, DuplicateScanResult> Handler { get; set; } =
            (_, _, _) => throw new InvalidOperationException("没有配置扫描结果。");

        public int CallCount { get; private set; }

        public MediaQuery? LastScope { get; private set; }

        public DuplicateScanOptions? LastOptions { get; private set; }

        /// <summary>When set, the scan waits for it instead of answering at once.</summary>
        public TaskCompletionSource<DuplicateScanResult>? Pending { get; set; }

        public Task<DuplicateScanResult> ScanAsync(
            Library library,
            ILibraryStore store,
            MediaQuery scope,
            DuplicateScanOptions options,
            IProgress<DuplicateScanProgress>? progress = null,
            CancellationToken cancellationToken = default)
        {
            CallCount++;
            LastScope = scope;
            LastOptions = options;

            return Pending?.Task ?? Task.FromResult(Handler(scope, options, cancellationToken));
        }
    }

    /// <summary>Counts the thumbnail requests and never produces one.</summary>
    private sealed class CountingThumbnailService : IThumbnailService
    {
        private int _calls;

        public int CallCount => Volatile.Read(ref _calls);

        public Task<string?> GetThumbnailAsync(
            Library library,
            MediaRecord record,
            CancellationToken cancellationToken = default)
        {
            Interlocked.Increment(ref _calls);
            return Task.FromResult<string?>(null);
        }

        public Task EnsureCacheWithinLimitAsync(
            Library library,
            CancellationToken cancellationToken = default) =>
            Task.CompletedTask;
    }
}
