using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Services;

/// <summary>
/// Duration based duplicate search: makes sure every video of the folder has a duration, then groups
/// the lengths that are within the tolerance.
/// </summary>
/// <remarks>
/// Durations come from <c>media_metadata</c>, so a folder the user already browsed by length is compared
/// without reading a single file. Only the videos that were never analysed are opened, one at a time
/// with a short pause in between, because the header of a video sits a few seeks away from where the
/// last reader was and running several analyses at once would only queue more seeks on a mechanical
/// disk. A video that is missing from the disk, or whose duration MediaInfo cannot read, is counted in
/// the result and left out of the comparison instead of failing the scan.
/// </remarks>
public sealed class DuplicateScanService : IDuplicateScanService
{
    /// <summary>Videos fetched from the database per round trip.</summary>
    private const int BatchSize = 24;

    /// <summary>Pause between two files, so that other readers keep their share of the disk.</summary>
    private static readonly TimeSpan PauseBetweenFiles = TimeSpan.FromMilliseconds(10);

    private readonly IMetadataService _metadata;

    /// <summary>Creates the scan with the metadata reader used to fill in missing durations.</summary>
    public DuplicateScanService(IMetadataService metadata) =>
        _metadata = metadata ?? throw new ArgumentNullException(nameof(metadata));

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

        var (_, _, measured) = await MeasureMissingDurationsAsync(
            library,
            store,
            scope,
            progress,
            cancellationToken).ConfigureAwait(false);

        progress?.Report(new DuplicateScanProgress(DuplicateScanStage.Grouping, 0, 0));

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

            // A video without a duration (never analysed, or analysed with nothing usable) cannot be
            // compared; it is reported as unreadable instead of silently disappearing.
            if (entry.DurationMs > 0)
            {
                comparable.Add(entry);
            }
        }

        var groups = DuplicateScanRules.Regroup(comparable, options.ToleranceMs, out var candidates);

        return new DuplicateScanResult
        {
            Groups = groups,
            Candidates = candidates,
            VideoCount = entries.Count,
            ComparedCount = comparable.Count,
            UnreadableCount = entries.Count - missing - comparable.Count,
            MissingCount = missing,
            ToleranceMs = options.ToleranceMs,
            IncludeSubfolders = options.IncludeSubfolders
        };
    }

    /// <summary>
    /// Reads the durations of the videos of <paramref name="scope"/> that were never analysed. The
    /// cursor advances by media id, so a file that has to be left for later is not read again in the
    /// same run and never hides the records behind it.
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
                        .EnsureMetadataAsync(record, library, store, _metadata, cancellationToken)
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
}
