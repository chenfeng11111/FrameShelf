using System.Collections.Concurrent;
using System.Globalization;
using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Produces and caches the thumbnails of a library. The thumbnail of a record is stored as
/// <c>&lt;library&gt;\.frameshelf\thumbnails\&lt;id&gt;.jpg</c> and is regenerated when the media
/// file was changed after the thumbnail was made. The cache is kept within the configured size limit
/// by deleting the least recently used thumbnails first.
/// </summary>
/// <remarks>
/// The pipeline follows the architecture document: the Windows Shell is asked first, videos fall
/// back to an ffmpeg frame and images to SkiaSharp. The first generator that succeeds wins.
/// </remarks>
public sealed class ThumbnailService : IThumbnailService
{
    /// <summary>Width and height of the generated thumbnails in pixels.</summary>
    private const int ThumbnailSize = 480;

    /// <summary>
    /// A thumbnail stays valid for one second after the media file was written; the tolerance
    /// absorbs the coarse timestamp resolution of the file system.
    /// </summary>
    private static readonly TimeSpan StaleTolerance = TimeSpan.FromSeconds(1);

    private readonly IAppSettingsService _settings;
    private readonly IThumbnailGenerator _shellGenerator;
    private readonly IThumbnailGenerator _videoGenerator;
    private readonly IThumbnailGenerator _imageGenerator;
    private readonly ThumbnailCache _cache;

    private readonly ConcurrentDictionary<string, Lazy<Task<string?>>> _inFlight =
        new(StringComparer.OrdinalIgnoreCase);

    /// <summary>
    /// Creates a service that generates the thumbnails with the Windows Shell, ffmpeg and SkiaSharp.
    /// </summary>
    public ThumbnailService(IAppSettingsService settings)
        : this(
            settings,
            new ShellThumbnailGenerator(),
            new FfmpegThumbnailGenerator(),
            new SkiaImageThumbnailGenerator(),
            new ThumbnailCache())
    {
    }

    /// <summary>
    /// Creates a service with the given generators. Intended for tests.
    /// </summary>
    internal ThumbnailService(
        IAppSettingsService settings,
        IThumbnailGenerator shellGenerator,
        IThumbnailGenerator videoGenerator,
        IThumbnailGenerator imageGenerator,
        ThumbnailCache? cache = null)
    {
        ArgumentNullException.ThrowIfNull(settings);
        ArgumentNullException.ThrowIfNull(shellGenerator);
        ArgumentNullException.ThrowIfNull(videoGenerator);
        ArgumentNullException.ThrowIfNull(imageGenerator);

        _settings = settings;
        _shellGenerator = shellGenerator;
        _videoGenerator = videoGenerator;
        _imageGenerator = imageGenerator;
        _cache = cache ?? new ThumbnailCache();
    }

    /// <inheritdoc />
    public async Task<string?> GetThumbnailAsync(
        Library library,
        MediaRecord record,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(record);

        cancellationToken.ThrowIfCancellationRequested();

        var mediaPath = record.ResolvePath(library.RootPath);
        var thumbnailPath = GetThumbnailPath(library, record);

        // Three file system queries decide whether a cached thumbnail can be reused; they are the
        // whole cost of a cache hit and must not run on the thread that realizes cards. A re-sort
        // realizes dozens of cards at once, and on a mechanical disk each query costs milliseconds.
        var status = await Task.Run(() => CheckCache(thumbnailPath, mediaPath), cancellationToken)
            .ConfigureAwait(false);

        if (status == CacheStatus.MediaMissing)
        {
            return null;
        }

        if (status == CacheStatus.Fresh)
        {
            // The thumbnail is in use, so it is not the next one the cache limit removes. The limit
            // itself is checked in the background: showing a card never waits for a directory scan.
            _ = Task.Run(() => _cache.Touch(thumbnailPath));
            _ = EnsureCacheWithinLimitAsync(library);
            return thumbnailPath;
        }

        var key = BuildKey(library, record);

        // The same record can be asked for more than once at the same time; the work is done once.
        var candidate = new Lazy<Task<string?>>(
            () => GenerateAsync(library, record, mediaPath, cancellationToken),
            LazyThreadSafetyMode.ExecutionAndPublication);

        var pending = _inFlight.GetOrAdd(key, candidate);

        if (ReferenceEquals(pending, candidate))
        {
            // The entry is removed as soon as the shared task completes, so a caller that gives up
            // early does not make the next caller start a second run.
            _ = candidate.Value.ContinueWith(
                static (_, state) =>
                {
                    var (dictionary, entryKey, entry) =
                        ((ConcurrentDictionary<string, Lazy<Task<string?>>>, string, Lazy<Task<string?>>))state!;

                    dictionary.TryRemove(new KeyValuePair<string, Lazy<Task<string?>>>(entryKey, entry));
                },
                (dictionary: _inFlight, key, candidate),
                CancellationToken.None,
                TaskContinuationOptions.ExecuteSynchronously,
                TaskScheduler.Default);
        }

        return await pending.Value.WaitAsync(cancellationToken).ConfigureAwait(false);
    }

    private async Task<string?> GenerateAsync(
        Library library,
        MediaRecord record,
        string mediaPath,
        CancellationToken cancellationToken)
    {
        return await Task.Run(
            () => GenerateCoreAsync(library, record, mediaPath, cancellationToken),
            cancellationToken).ConfigureAwait(false);
    }

    private async Task<string?> GenerateCoreAsync(
        Library library,
        MediaRecord record,
        string mediaPath,
        CancellationToken cancellationToken)
    {
        var directory = library.ThumbnailDirectory;
        var thumbnailPath = GetThumbnailPath(library, record);

        try
        {
            Directory.CreateDirectory(directory);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            return null;
        }

        var tempPath = Path.Combine(
            directory,
            record.Id.ToString(CultureInfo.InvariantCulture) + "." + Guid.NewGuid().ToString("N") + ".tmp");

        try
        {
            var produced = await ProduceAsync(mediaPath, tempPath, record.Kind, cancellationToken)
                .ConfigureAwait(false);

            if (!produced)
            {
                return null;
            }

            try
            {
                var previousBytes = GetFileLength(thumbnailPath);

                // The thumbnail appears at once; a half written file is never visible.
                File.Move(tempPath, thumbnailPath, overwrite: true);

                _cache.Track(directory, GetFileLength(thumbnailPath) - previousBytes);
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                return File.Exists(thumbnailPath) ? thumbnailPath : null;
            }

            await EnsureCacheWithinLimitAsync(library).ConfigureAwait(false);

            return thumbnailPath;
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            return null;
        }
        finally
        {
            TryDelete(tempPath);
        }
    }

    private async Task<bool> ProduceAsync(
        string mediaPath,
        string tempPath,
        MediaKind kind,
        CancellationToken cancellationToken)
    {
        var request = new ThumbnailRequest(
            mediaPath,
            tempPath,
            kind,
            _settings.Current.FfmpegPath);

        if (await _shellGenerator.TryGenerateAsync(request, cancellationToken).ConfigureAwait(false))
        {
            return true;
        }

        cancellationToken.ThrowIfCancellationRequested();

        var generator = kind == MediaKind.Video ? _videoGenerator : _imageGenerator;

        return await generator.TryGenerateAsync(request, cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public async Task EnsureCacheWithinLimitAsync(
        Library library,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);

        try
        {
            var limit = _settings.Current.ThumbnailCacheLimitBytes;

            if (limit <= 0)
            {
                return;
            }

            await _cache
                .EnforceLimitAsync(library.ThumbnailDirectory, limit, cancellationToken)
                .ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // The cache stays as it is; the next request tries again.
        }
    }

    private static long GetFileLength(string path)
    {
        try
        {
            return File.Exists(path) ? new FileInfo(path).Length : 0;
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            return 0;
        }
    }

    /// <summary>Reports whether the cached thumbnail of a media file can be used.</summary>
    private enum CacheStatus
    {
        /// <summary>The media file itself is gone; no thumbnail can be shown.</summary>
        MediaMissing,

        /// <summary>The cached thumbnail is up to date.</summary>
        Fresh,

        /// <summary>The media file was changed after the thumbnail was made.</summary>
        Stale
    }

    /// <summary>Checks the media file and its cached thumbnail; runs on a worker thread.</summary>
    private static CacheStatus CheckCache(string thumbnailPath, string mediaPath)
    {
        if (!File.Exists(mediaPath))
        {
            return CacheStatus.MediaMissing;
        }

        return IsFresh(thumbnailPath, mediaPath) ? CacheStatus.Fresh : CacheStatus.Stale;
    }

    /// <summary>
    /// Returns true when the cached thumbnail is newer than the media file.
    /// </summary>
    private static bool IsFresh(string thumbnailPath, string mediaPath)
    {
        try
        {
            if (!File.Exists(thumbnailPath))
            {
                return false;
            }

            var thumbnailWrite = File.GetLastWriteTimeUtc(thumbnailPath);
            var mediaWrite = File.GetLastWriteTimeUtc(mediaPath);

            return mediaWrite - thumbnailWrite <= StaleTolerance;
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            return false;
        }
    }

    private static string GetThumbnailPath(Library library, MediaRecord record) =>
        Path.Combine(
            library.ThumbnailDirectory,
            record.Id.ToString(CultureInfo.InvariantCulture) + ".jpg");

    private static string BuildKey(Library library, MediaRecord record) =>
        library.RootPath + "|" + record.Id.ToString(CultureInfo.InvariantCulture);

    private static void TryDelete(string path)
    {
        try
        {
            if (File.Exists(path))
            {
                File.Delete(path);
            }
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // The temporary file is removed again by the next run.
        }
    }
}
