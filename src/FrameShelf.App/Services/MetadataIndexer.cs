using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>Progress of a <see cref="MetadataIndexer"/> run.</summary>
/// <param name="Total">Videos of the folder without metadata when the run started.</param>
/// <param name="Completed">Videos analysed so far; includes the ones that yielded nothing.</param>
/// <param name="Indexed">Videos of those that produced a usable duration.</param>
public readonly record struct MetadataIndexProgress(int Total, int Completed, int Indexed);

/// <summary>
/// Reads the technical metadata of the videos of one folder in the background, so that the duration is
/// known for the videos the user is looking at instead of only for the ones that were selected once.
/// </summary>
/// <remarks>
/// <para>
/// The detail panel analyses the selected file, so a library that was never browsed file by file has no
/// durations at all; sorting by duration would then fall back to the file name for every video. This
/// indexer walks the videos of the folder the user selected, one file at a time, and stores the results
/// in the library database. It never reads outside that folder: an aggregate view such as "全部媒体"
/// has no folder of its own, so nothing is read for it. The caller decides when it runs: the browser
/// only asks for a folder while the list is sorted by duration.
/// </para>
/// <para>
/// A single file at a time, plus a short pause between files, keeps the disk usable for everything else.
/// That matters on a mechanical disk: the header of a video sits a few seeks away from wherever the
/// last reader was, and running several analyses at once would only add more seeks to the queue.
/// </para>
/// <para>
/// A video stays pending while its file is missing, so it is picked up again once the file is back.
/// A video that was analysed but has no usable duration is stored with an empty metadata row: the row
/// is the record of the attempt, and it stops the same broken file from being read on every start.
/// </para>
/// </remarks>
public sealed class MetadataIndexer : IDisposable
{
    /// <summary>Videos fetched from the database per round trip.</summary>
    private const int BatchSize = 24;

    /// <summary>Pause between two files, so that other readers keep their share of the disk.</summary>
    private static readonly TimeSpan PauseBetweenFiles = TimeSpan.FromMilliseconds(10);

    private readonly Library _library;
    private readonly ILibraryStore _store;
    private readonly IMetadataService _metadata;
    private readonly SynchronizationContext? _context;
    private readonly object _sync = new();

    private Task _run = Task.CompletedTask;
    private CancellationTokenSource? _runCancellation;
    private MediaQuery? _pendingScope;
    private bool _disposed;

    /// <summary>Creates an indexer for one open library.</summary>
    public MetadataIndexer(Library library, ILibraryStore store, IMetadataService metadata)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _metadata = metadata ?? throw new ArgumentNullException(nameof(metadata));

        // Progress is reported on the thread that created the indexer (the UI thread), so that the
        // binding does not have to marshal it. Without a context (tests) the events run inline.
        _context = SynchronizationContext.Current;
    }

    /// <summary>Raised for every analysed video, on the creating thread when there is one.</summary>
    public event EventHandler<MetadataIndexProgress>? Progressed;

    /// <summary>
    /// Raised when a run ends, whether it finished, was stopped or failed. The argument holds the
    /// totals of that run, so a listener can tell whether anything was measured at all.
    /// </summary>
    public event EventHandler<MetadataIndexProgress>? Finished;

    /// <summary>
    /// Starts (or re-targets) the background walk for the videos of <paramref name="scope"/>, which is
    /// the folder the user selected. Nothing outside that folder is ever read.
    /// </summary>
    public void Request(MediaQuery scope)
    {
        ArgumentNullException.ThrowIfNull(scope);

        lock (_sync)
        {
            if (_disposed)
            {
                return;
            }

            if (!_run.IsCompleted && _runCancellation is not null)
            {
                // The running loop switches to the new folder at its next iteration.
                _pendingScope = scope;
                return;
            }

            // No run, or the previous one is only unwinding after Stop(): the request is handled here.
            _pendingScope = null;
            var cancellation = new CancellationTokenSource();
            _runCancellation = cancellation;
            _run = RunAsync(scope, cancellation);
        }
    }

    /// <summary>
    /// Stops the current run; whatever was not read yet stays pending for the next request. A later
    /// <see cref="Request"/> starts a new run.
    /// </summary>
    public void Stop()
    {
        CancellationTokenSource? cancellation;

        lock (_sync)
        {
            _pendingScope = null;
            cancellation = _runCancellation;
            _runCancellation = null;
        }

        // The run owns the disposal of its token source; cancelling is all that is needed here.
        cancellation?.Cancel();
    }

    /// <summary>Completes when the current run is over, including the batches it still had queued.</summary>
    public Task WaitForIdleAsync()
    {
        lock (_sync)
        {
            return _run;
        }
    }

    /// <summary>Stops the run for good; the library may be closed afterwards.</summary>
    public void Dispose()
    {
        lock (_sync)
        {
            if (_disposed)
            {
                return;
            }

            _disposed = true;
        }

        Stop();
    }

    private async Task RunAsync(MediaQuery scope, CancellationTokenSource cancellation)
    {
        var token = cancellation.Token;
        var total = 0;
        var completed = 0;
        var indexed = 0;

        try
        {
            total = await _store.CountVideosWithoutMetadataAsync(scope, token).ConfigureAwait(false);

            // The cursor advances by media id, so a file that has to be left for later is not read
            // again in the same run and never hides the records behind it.
            var cursor = 0L;

            while (true)
            {
                token.ThrowIfCancellationRequested();

                var requested = TakeScope();

                if (requested is not null && !IsSameScope(requested, scope))
                {
                    // Another folder was opened: the rest of this one is no longer wanted.
                    scope = requested;
                    cursor = 0;
                    completed = 0;
                    indexed = 0;
                    total = await _store.CountVideosWithoutMetadataAsync(scope, token).ConfigureAwait(false);
                }

                var batch = await _store
                    .QueryVideosWithoutMetadataAsync(scope, cursor, BatchSize, token)
                    .ConfigureAwait(false);

                if (batch.Count == 0)
                {
                    break;
                }

                cursor = batch[^1].Id;

                foreach (var record in batch)
                {
                    token.ThrowIfCancellationRequested();

                    if (IsScopeStale(scope))
                    {
                        // Another folder was opened; the outer loop switches to it right away instead
                        // of finishing the rest of this batch.
                        break;
                    }

                    if (await IndexAsync(record, token).ConfigureAwait(false))
                    {
                        indexed++;
                    }

                    completed++;
                    RaiseProgress(new MetadataIndexProgress(Math.Max(total, completed), completed, indexed));

                    await Task.Delay(PauseBetweenFiles, token).ConfigureAwait(false);
                }
            }
        }
        catch (OperationCanceledException)
        {
            // The folder changed, the whole library is shown again, or the library was closed.
        }
        catch (Exception)
        {
            // Reading a library is best effort; whatever is left is picked up by the next request.
        }
        finally
        {
            lock (_sync)
            {
                if (ReferenceEquals(_runCancellation, cancellation))
                {
                    _runCancellation = null;
                }
            }

            cancellation.Dispose();
            Raise(() => Finished?.Invoke(
                this,
                new MetadataIndexProgress(Math.Max(total, completed), completed, indexed)));
        }
    }

    /// <summary>
    /// Analyses one video and stores the result. Returns true when a duration was found.
    /// </summary>
    private async Task<bool> IndexAsync(MediaRecord record, CancellationToken cancellationToken)
    {
        var path = record.ResolvePath(_library.RootPath);

        if (!File.Exists(path))
        {
            // The file is gone for now. No row is written, so the video is analysed once the file is
            // back; the cursor moves past it and the run does not come back to it.
            return false;
        }

        MediaMetadata? metadata;

        try
        {
            metadata = await _metadata.ExtractAsync(path, MediaKind.Video, cancellationToken)
                .ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            metadata = null;
        }

        // An empty row records that the file was analysed and that nothing usable came back, so a
        // video that MediaInfo cannot read is not opened again on every start.
        await _store
            .SaveMetadataAsync(
                record.Id,
                metadata ?? new MediaMetadata { ExtractedAt = DateTimeOffset.UtcNow },
                cancellationToken)
            .ConfigureAwait(false);

        return metadata?.Duration is { } duration && duration > TimeSpan.Zero;
    }

    private MediaQuery? TakeScope()
    {
        lock (_sync)
        {
            var scope = _pendingScope;
            _pendingScope = null;
            return scope;
        }
    }

    /// <summary>True when a request for another folder is waiting to be handled.</summary>
    private bool IsScopeStale(MediaQuery scope)
    {
        lock (_sync)
        {
            return _pendingScope is { } pending && !IsSameScope(pending, scope);
        }
    }

    /// <summary>Two scopes are the same folder when they select the same media files.</summary>
    private static bool IsSameScope(MediaQuery left, MediaQuery right) =>
        left.LocationKind == right.LocationKind
        && left.IncludeSubfolders == right.IncludeSubfolders
        && string.Equals(left.Folder, right.Folder, StringComparison.OrdinalIgnoreCase);

    private void RaiseProgress(MetadataIndexProgress progress) =>
        Raise(() => Progressed?.Invoke(this, progress));

    private void Raise(Action action)
    {
        if (_context is null)
        {
            action();
            return;
        }

        _context.Post(static state => ((Action)state!)(), action);
    }
}