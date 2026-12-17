using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Services;

/// <summary>
/// 基于时长的查重：先确保文件夹中的每个视频都有时长，再对落在容差范围内的长度进行分组。
/// </summary>
/// <remarks>
/// 时长来自 <c>media_metadata</c>，因此用户已按长度浏览过的文件夹无需读取任何文件即可完成比较。
/// 只有从未分析过的视频才会被打开，而且逐个打开、之间留出短暂停顿，因为视频的文件头距离
/// 上一个读取位置有几次寻道，同时运行多个分析只会在机械硬盘上排队更多寻道。
/// 磁盘上缺失的视频，或 MediaInfo 无法读取时长的视频，会被记入结果并排除在比较之外，
/// 而不会让扫描失败。
/// </remarks>
public sealed class DuplicateScanService : IDuplicateScanService
{
    /// <summary>每次数据库往返所获取的视频数量。</summary>
    private const int BatchSize = 24;

    /// <summary>两个文件之间的停顿，好让其他读取方仍能分到自己的磁盘份额。</summary>
    private static readonly TimeSpan PauseBetweenFiles = TimeSpan.FromMilliseconds(10);

    private readonly IMetadataService _metadata;
    private readonly IThumbnailService _thumbnails;
    private readonly MediaPlaybackCoordinator? _playbackCoordinator;

    /// <summary>使用负责补齐时长和缩略图哈希的读取器创建本次扫描。</summary>
    public DuplicateScanService(
        IMetadataService metadata,
        IThumbnailService thumbnails,
        MediaPlaybackCoordinator? playbackCoordinator = null)
    {
        _metadata = metadata ?? throw new ArgumentNullException(nameof(metadata));
        _thumbnails = thumbnails ?? throw new ArgumentNullException(nameof(thumbnails));
        _playbackCoordinator = playbackCoordinator;
    }

    /// <inheritdoc />
    public async Task<DuplicateScanResult> ScanAsync(
        Library library,
        ILibraryStore store,
        MediaQuery scope,
        DuplicateScanOptions options,
        IProgress<DuplicateScanProgress>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(scope);
        ArgumentNullException.ThrowIfNull(options);

        await MeasureMissingDurationsAsync(
            library,
            store,
            scope,
            progress,
            cancellationToken).ConfigureAwait(false);

        var entries = await store.QueryVideoDurationsAsync(scope, cancellationToken).ConfigureAwait(false);
        var comparable = new List<VideoDurationEntry>(entries.Count);
        var missing = 0;

        foreach (var entry in entries)
        {
            cancellationToken.ThrowIfCancellationRequested();

            if (!File.Exists(entry.Record.ResolvePath(library.RootPath)))
            {
                missing++;
                continue;
            }

            // 没有时长的视频（从未分析过，或分析后没有得到可用结果）无法参与比较；
            // 它会被记为不可读，而不是悄悄消失。
            if (entry.DurationMs > 0)
            {
                comparable.Add(entry);
            }
        }

        // 长度与其他任何视频都不同的视频永远不可能进入某个分组，因此它根本不需要画面；
        // 这样可避免长度各异的文件夹生成缩略图。
        var couldBeCompared = DuplicateScanRules.PicturesThatCouldBeCompared(
            comparable,
            DuplicateScanRules.MaxToleranceMs);

        var (fingerprinted, fingerprintMissing) = await CompareThumbnailsAsync(
            library,
            couldBeCompared,
            options.CompareThumbnails,
            progress,
            cancellationToken).ConfigureAwait(false);

        // 此时所有时长都已确定，所有可用的缩略图都已计算哈希：分组是纯内存操作，
        // 因此窗口可以一直显示进度直到完成。
        progress?.Report(new DuplicateScanProgress(DuplicateScanStage.Grouping, 0, 0));

        var groups = DuplicateScanRules.Regroup(
            comparable,
            options.ToleranceMs,
            options.CompareThumbnails,
            out var candidates);

        return new DuplicateScanResult
        {
            Groups = groups,
            Candidates = candidates,
            VideoCount = entries.Count,
            ComparedCount = comparable.Count,
            UnreadableCount = entries.Count - missing - comparable.Count,
            MissingCount = missing,
            FingerprintedCount = fingerprinted,
            FingerprintMissingCount = fingerprintMissing,
            ComparedThumbnails = options.CompareThumbnails,
            ToleranceMs = options.ToleranceMs,
            IncludeSubfolders = options.IncludeSubfolders
        };
    }

    /// <summary>
    /// 读取 <paramref name="scope"/> 中从未分析过的视频的时长。游标按媒体 ID 前进，
    /// 因此在同一次运行中，不得不留到之后处理的文件不会被再次读取，
    /// 也永远不会遮挡它后面的记录。
    /// </summary>
    private async Task<(int Total, int Completed, int Indexed)> MeasureMissingDurationsAsync(
        Library library,
        ILibraryStore store,
        MediaQuery scope,
        IProgress<DuplicateScanProgress>? progress,
        CancellationToken cancellationToken)
    {
        var total = await store
            .CountVideosWithoutMetadataAsync(scope, cancellationToken)
            .ConfigureAwait(false);
        var completed = 0;
        var indexed = 0;

        if (total == 0)
        {
            return (0, 0, 0);
        }

        progress?.Report(new DuplicateScanProgress(DuplicateScanStage.MeasuringDurations, 0, total));

        var cursor = 0L;

        while (true)
        {
            cancellationToken.ThrowIfCancellationRequested();

            var batch = await store
                .QueryVideosWithoutMetadataAsync(scope, cursor, BatchSize, cancellationToken)
                .ConfigureAwait(false);

            if (batch.Count == 0)
            {
                break;
            }

            cursor = batch[^1].Id;

            foreach (var record in batch)
            {
                cancellationToken.ThrowIfCancellationRequested();

                if (await VideoDurationReader
                        .EnsureMetadataAsync(
                            record,
                            library,
                            store,
                            _metadata,
                            cancellationToken,
                            _playbackCoordinator)
                        .ConfigureAwait(false))
                {
                    indexed++;
                }

                completed++;
                progress?.Report(new DuplicateScanProgress(
                    DuplicateScanStage.MeasuringDurations,
                    completed,
                    Math.Max(total, completed)));

                await Task.Delay(PauseBetweenFiles, cancellationToken).ConfigureAwait(false);
            }
        }

        return (Math.Max(total, completed), completed, indexed);
    }

    /// <summary>
    /// 对候选视频的缩略图计算哈希，以便比较它们的画面。所用缩略图就是浏览区显示
    /// （并缓存在资源库内）的那一张，因此用户已经看过的视频只需解码；从未显示过的视频会向
    /// <see cref="IThumbnailService"/> 请求，它可能先生成缩略图。没有缩略图的视频哈希保持为
    /// null，并被记为「画面未知」，而不会让扫描失败。
    /// </summary>
    private async Task<(int Hashed, int Missing)> CompareThumbnailsAsync(
        Library library,
        IReadOnlyList<VideoDurationEntry> candidates,
        bool enabled,
        IProgress<DuplicateScanProgress>? progress,
        CancellationToken cancellationToken)
    {
        if (!enabled || candidates.Count == 0)
        {
            return (0, 0);
        }

        progress?.Report(new DuplicateScanProgress(
            DuplicateScanStage.ComparingThumbnails,
            0,
            candidates.Count));

        var hashed = 0;
        var missing = 0;

        for (var index = 0; index < candidates.Count; index++)
        {
            cancellationToken.ThrowIfCancellationRequested();

            var entry = candidates[index];

            try
            {
                var path = await _thumbnails
                    .GetThumbnailAsync(library, entry.Record, cancellationToken)
                    .ConfigureAwait(false);

                if (!string.IsNullOrWhiteSpace(path) && ThumbnailFingerprint.TryCompute(path, out var hash))
                {
                    entry.VisualHash = hash;
                    hashed++;
                }
                else
                {
                    missing++;
                }
            }
            catch (OperationCanceledException)
            {
                throw;
            }
            catch (Exception)
            {
                // 无法生成的缩略图只会让画面变为未知。
                missing++;
            }

            progress?.Report(new DuplicateScanProgress(
                DuplicateScanStage.ComparingThumbnails,
                index + 1,
                candidates.Count));
        }

        return (hashed, missing);
    }
}
