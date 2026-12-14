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

        // 建议保留的副本保持未勾选，另一个则勾选以待移除。
        Assert.False(group.Items[0].IsChecked);
        Assert.True(group.Items[0].IsSuggestedKeep);
        Assert.Equal("建议保留", group.Items[0].KeepBadgeText);
        Assert.True(group.Items[1].IsChecked);

        // 这里不涉及缩略图：画面未知，由时长决定。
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

        // 严格容差：相差 0.6 秒不再算作匹配。
        viewModel.SelectedTolerance = viewModel.ToleranceOptions[0];

        Assert.Empty(viewModel.Groups);
        Assert.False(viewModel.HasGroups);
        Assert.Equal(1, fixture.Scan.CallCount);
        Assert.False(string.IsNullOrWhiteSpace(viewModel.EmptyMessage));
    }

    [Fact]
    public async Task TheSavedToleranceIsRestored()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 12_500));
        var settings = new FakeSettings();
        settings.Current.DuplicateToleranceMs = 3_000;

        using var viewModel = fixture.CreateViewModel(settings);
        await viewModel.WaitForScanAsync();

        Assert.Equal(3_000, viewModel.SelectedTolerance.ToleranceMs);
        Assert.Equal(3_000, fixture.Scan.LastOptions!.ToleranceMs);
        Assert.Single(viewModel.Groups);
        Assert.Equal(0, settings.Saves);
    }

    [Fact]
    public async Task ASavedToleranceOutsideTheOfferedListIsNormalized()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_100));
        var settings = new FakeSettings();
        settings.Current.DuplicateToleranceMs = 2_000;

        using var viewModel = fixture.CreateViewModel(settings);
        await viewModel.WaitForScanAsync();

        Assert.Equal(1_000, viewModel.SelectedTolerance.ToleranceMs);
        Assert.Equal(1_000, fixture.Scan.LastOptions!.ToleranceMs);
    }

    [Fact]
    public async Task ChoosingAToleranceIsSaved()
    {
        using var fixture = await Fixture.CreateAsync(
            Candidate(1, "a.mp4", 10_000),
            Candidate(2, "b.mp4", 10_600));
        var settings = new FakeSettings();

        using var viewModel = fixture.CreateViewModel(settings);
        await viewModel.WaitForScanAsync();

        var tolerance = viewModel.ToleranceOptions.Single(option => option.ToleranceMs == 3_000);
        viewModel.SelectedTolerance = tolerance;

        Assert.Equal(3_000, settings.Current.DuplicateToleranceMs);
        Assert.Equal(1, settings.Saves);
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

        // 这些记录无法生成缩略图，因此保留占位图，并且不会抛出异常。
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

        // 按时长分出的组再按画面拆分：一对副本和一个画面不同的单独片段。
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

        // 窗口已经打开，但比对尚未开始：没有分组、没有预览、没有选中项。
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

        // 新一轮采集运行时，界面上不会保留上一轮的结果。
        Assert.True(viewModel.IsScanning);
        Assert.Empty(viewModel.Groups);
        Assert.Null(viewModel.CurrentItem);

        fixture.Scan.Pending.SetResult(Fixture.BuildResult(candidates.Length, candidates));
        await viewModel.WaitForScanAsync();

        Assert.Single(viewModel.Groups);
    }

    [Fact]
    public async Task AManualGroupStaysAtThePositionOfItsTopmostRow()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        // 第二行（10.1 秒）与第三行（10.2 秒）合并：合并组应停在第二行的位置，即第一条剩余项之后。
        viewModel.HandleRowClick(Find(viewModel, "sea - copy.mp4"), control: false, shift: false);
        viewModel.HandleRowClick(Find(viewModel, "forest.mp4"), control: true, shift: false);
        viewModel.MergeSelectedCommand.Execute(null);

        Assert.Equal(3, viewModel.Groups.Count);
        Assert.Equal("sea.mp4", viewModel.Groups[0].Items[0].FileName);
        Assert.True(viewModel.Groups[1].IsManual);
        Assert.Equal(
            ["sea - copy.mp4", "forest.mp4"],
            viewModel.Groups[1].Items.Select(item => item.FileName));
        Assert.Equal("forest - copy.mp4", viewModel.Groups[2].Items[0].FileName);
    }

    [Fact]
    public async Task MergingTheFirstRowsKeepsTheGroupAtTheTop()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        // 第一行参与合并时，合并组回到列表最上面。
        viewModel.HandleRowClick(Find(viewModel, "sea.mp4"), control: false, shift: false);
        viewModel.HandleRowClick(Find(viewModel, "forest.mp4"), control: true, shift: false);
        viewModel.MergeSelectedCommand.Execute(null);

        Assert.True(viewModel.Groups[0].IsManual);
        Assert.Equal(["sea.mp4", "forest.mp4"], viewModel.Groups[0].Items.Select(item => item.FileName));
    }

    [Fact]
    public async Task MergingRowsMakesOneManualGroupOutOfDifferentPictures()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        Assert.Equal(2, viewModel.Groups.Count);

        var seaCopy = Find(viewModel, "sea - copy.mp4");
        var forest = Find(viewModel, "forest.mp4");

        viewModel.HandleRowClick(seaCopy, control: false, shift: false);
        viewModel.HandleRowClick(forest, control: true, shift: false);

        Assert.Equal(2, viewModel.SelectedRowCount);
        Assert.True(viewModel.CanMergeSelection);

        viewModel.MergeSelectedCommand.Execute(null);

        var manual = Assert.Single(viewModel.Groups, group => group.IsManual);
        Assert.Equal(DuplicateGroupVisualKind.Manual, manual.VisualKind);
        Assert.Equal(["sea - copy.mp4", "forest.mp4"], manual.Items.Select(item => item.FileName));
        Assert.Contains("手动合并", manual.HeaderText);
        Assert.Contains("手动合并", manual.DetailText);

        // 较大的文件会被保留；另一个即使封面不同，也会被勾选以待移除。
        var keep = Assert.Single(manual.Items, item => item.IsSuggestedKeep);
        Assert.Equal("sea - copy.mp4", keep.FileName);
        Assert.Equal("保留", keep.KeepBadgeText);
        Assert.False(keep.IsChecked);

        var copy = Assert.Single(manual.Items, item => !item.IsSuggestedKeep);
        Assert.True(copy.IsVisuallyDifferent);
        Assert.False(copy.ShowVisuallyDifferentBadge);
        Assert.True(copy.IsChecked);

        // 两个画面配对剩下的条目仍然可见，各自独立且不带「保留」标记：
        // 它们的组里已经没有副本了。
        Assert.Equal(3, viewModel.Groups.Count);
        var singles = viewModel.Groups.Where(group => group.VisualKind == DuplicateGroupVisualKind.SinglePicture).ToList();
        Assert.Equal(2, singles.Count);
        Assert.All(singles, group => Assert.DoesNotContain(group.Items, item => item.IsSuggestedKeep));
    }

    [Fact]
    public async Task ChoosingAnotherCopyToKeepSwapsWhichOneIsRemoved()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        viewModel.HandleRowClick(Find(viewModel, "sea - copy.mp4"), control: false, shift: false);
        viewModel.HandleRowClick(Find(viewModel, "forest.mp4"), control: true, shift: false);
        viewModel.MergeSelectedCommand.Execute(null);

        var manual = Assert.Single(viewModel.Groups, group => group.IsManual);
        var other = Assert.Single(manual.Items, item => !item.IsSuggestedKeep);

        viewModel.SelectItem(other);
        Assert.True(viewModel.CanSetKeepCurrent);

        viewModel.SetKeepCommand.Execute(null);

        manual = Assert.Single(viewModel.Groups, group => group.IsManual);
        var keep = Assert.Single(manual.Items, item => item.IsSuggestedKeep);
        var removed = Assert.Single(manual.Items, item => !item.IsSuggestedKeep);

        Assert.Equal("forest.mp4", keep.FileName);
        Assert.False(keep.IsChecked);
        Assert.Equal("sea - copy.mp4", removed.FileName);
        Assert.True(removed.IsChecked);
        Assert.Equal("forest.mp4", viewModel.CurrentItem!.FileName);

        viewModel.RemoveSelectedCommand.Execute(null);
        Assert.Equal(["sea - copy.mp4"], viewModel.Result!.Remove.Select(record => record.FileName));
    }

    [Fact]
    public async Task DissolvingAManualGroupRestoresTheAutomaticGroups()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        viewModel.HandleRowClick(Find(viewModel, "sea - copy.mp4"), control: false, shift: false);
        viewModel.HandleRowClick(Find(viewModel, "forest.mp4"), control: true, shift: false);
        viewModel.MergeSelectedCommand.Execute(null);

        var manual = Assert.Single(viewModel.Groups, group => group.IsManual);
        viewModel.HandleRowClick(manual.Items[0], control: false, shift: false);
        Assert.True(viewModel.CanDissolveSelection);

        viewModel.DissolveSelectedCommand.Execute(null);

        Assert.Equal(2, viewModel.Groups.Count);
        Assert.All(viewModel.Groups, group => Assert.Equal(DuplicateGroupVisualKind.SamePicture, group.VisualKind));
        Assert.DoesNotContain(viewModel.Groups, group => group.IsManual);
    }

    [Fact]
    public async Task AManualGroupSurvivesAToleranceChange()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        viewModel.HandleRowClick(Find(viewModel, "sea - copy.mp4"), control: false, shift: false);
        viewModel.HandleRowClick(Find(viewModel, "forest.mp4"), control: true, shift: false);
        viewModel.MergeSelectedCommand.Execute(null);

        // 严格容差不会按任何时长分组，但手动创建的分组依然保留。
        viewModel.SelectedTolerance = viewModel.ToleranceOptions[0];

        var manual = Assert.Single(viewModel.Groups, group => group.IsManual);
        Assert.Equal(2, manual.Items.Count);
    }

    [Fact]
    public async Task SelectionSupportsCtrlAndShiftLikeTheBrowser()
    {
        using var fixture = await Fixture.CreateAsync(FourVideos());
        using var viewModel = fixture.CreateViewModel();
        await viewModel.WaitForScanAsync();

        var rows = viewModel.Groups.SelectMany(group => group.Items).ToList();

        viewModel.HandleRowClick(rows[0], control: false, shift: false);
        Assert.Equal(1, viewModel.SelectedRowCount);

        viewModel.HandleRowClick(rows[2], control: true, shift: false);
        Assert.Equal(2, viewModel.SelectedRowCount);

        viewModel.HandleRowClick(rows[3], control: false, shift: true);

        // Shift 会用从锚点开始的区间替换选中项，与浏览区的行为一致。
        Assert.Equal(2, viewModel.SelectedRowCount);
        Assert.True(rows[2].IsSelected);
        Assert.True(rows[3].IsSelected);
        Assert.False(rows[0].IsSelected);

        // 普通点击会替换整个选中项。
        viewModel.HandleRowClick(rows[1], control: false, shift: false);
        Assert.Equal(1, viewModel.SelectedRowCount);
        Assert.True(rows[1].IsSelected);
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

    private static DuplicateItemViewModel Find(DuplicateVideosDialogViewModel viewModel, string fileName) =>
        viewModel.Groups.SelectMany(group => group.Items).Single(item => item.FileName == fileName);

    /// <summary>四个时长相近的视频：两个海洋片段的副本和两个森林片段的副本。</summary>
    private static DuplicateCandidate[] FourVideos() =>
    [
        Candidate(1, "sea.mp4", 10_000, size: 900, hash: 0UL),
        Candidate(2, "sea - copy.mp4", 10_100, size: 800, hash: 0UL),
        Candidate(3, "forest.mp4", 10_200, size: 700, hash: ulong.MaxValue),
        Candidate(4, "forest - copy.mp4", 10_300, size: 600, hash: ulong.MaxValue)
    ];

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

        /// <summary>假扫描为给定候选项返回的结果。</summary>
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

        public DuplicateVideosDialogViewModel CreateViewModel(IAppSettingsService? settings = null) => new(
            Library,
            Path.Combine("旅行"),
            Store,
            Scan,
            Thumbnails,
            new PreviewViewModel(Thumbnails),
            CancellationToken.None,
            settings);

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

        /// <summary>设置后，扫描会等待它完成，而不是立即返回结果。</summary>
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

    private sealed class FakeSettings : IAppSettingsService
    {
        public AppSettings Current { get; } = new();

        public int Saves { get; private set; }

        public void Load()
        {
        }

        public void Save() => Saves++;

        public void AddRecentLibrary(Library library)
        {
        }

        public void RemoveRecentLibrary(string rootPath)
        {
        }
    }

    /// <summary>统计缩略图请求次数，但从不生成缩略图。</summary>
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
