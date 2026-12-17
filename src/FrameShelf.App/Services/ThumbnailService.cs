using System.Collections.Concurrent;
using System.Globalization;
using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 生成并缓存资源库的缩略图。某条记录的缩略图保存为
/// <c>&lt;library&gt;\.frameshelf\thumbnails\&lt;id&gt;.jpg</c>，当媒体文件在缩略图生成之后被修改时会重新生成。
/// 缓存通过优先删除最久未使用的缩略图，保持在配置的大小上限之内。
/// </summary>
/// <remarks>
/// 处理流程遵循架构文档：先请求 Windows Shell，视频回退到 ffmpeg 抽帧，图片回退到 SkiaSharp。
/// 第一个成功的生成器胜出。
/// </remarks>
public sealed class ThumbnailService : IThumbnailService
{
    /// <summary>生成的缩略图宽度和高度，单位为像素。</summary>
    private const int ThumbnailSize = 480;

    /// <summary>
    /// 缩略图在媒体文件写入后的一秒之内仍然有效；这点容差用于吸收文件系统粗糙的
    /// 时间戳精度。
    /// </summary>
    private static readonly TimeSpan StaleTolerance = TimeSpan.FromSeconds(1);

    private readonly IAppSettingsService _settings;
    private readonly IThumbnailGenerator _shellGenerator;
    private readonly IThumbnailGenerator _videoGenerator;
    private readonly IThumbnailGenerator _imageGenerator;
    private readonly ThumbnailCache _cache;
    private readonly MediaPlaybackCoordinator _playbackCoordinator;
    private readonly SemaphoreSlim _generationGate = new(1, 1);

    private readonly ConcurrentDictionary<string, Lazy<Task<string?>>> _inFlight =
        new(StringComparer.OrdinalIgnoreCase);

    /// <summary>
    /// 创建使用 Windows Shell、ffmpeg 和 SkiaSharp 生成缩略图的服务。
    /// </summary>
    public ThumbnailService(IAppSettingsService settings, MediaPlaybackCoordinator? playbackCoordinator = null)
        : this(
            settings,
            new ShellThumbnailGenerator(),
            new FfmpegThumbnailGenerator(),
            new SkiaImageThumbnailGenerator(),
            new ThumbnailCache(),
            playbackCoordinator)
    {
    }

    /// <summary>
    /// 创建使用给定生成器的服务，供测试使用。
    /// </summary>
    internal ThumbnailService(
        IAppSettingsService settings,
        IThumbnailGenerator shellGenerator,
        IThumbnailGenerator videoGenerator,
        IThumbnailGenerator imageGenerator,
        ThumbnailCache? cache = null,
        MediaPlaybackCoordinator? playbackCoordinator = null)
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
        _playbackCoordinator = playbackCoordinator ?? new MediaPlaybackCoordinator();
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

        // 三次文件系统查询决定能否复用已缓存的缩略图；它们构成一次缓存命中的全部开销，
        // 因此不能在创建卡片实例的线程上执行。一次重新排序会同时创建几十张卡片，
        // 而在机械硬盘上每次查询都要花上几毫秒。
        var status = await Task.Run(() => CheckCache(thumbnailPath, mediaPath), cancellationToken)
            .ConfigureAwait(false);

        if (status == CacheStatus.MediaMissing)
        {
            return null;
        }

        if (status == CacheStatus.Fresh)
        {
            // 缩略图正在使用中，因此不会是缓存上限下次删除的对象。上限本身在后台检查：
            // 显示卡片从不等待目录扫描。
            _ = Task.Run(() => _cache.Touch(thumbnailPath));
            _ = EnsureCacheWithinLimitAsync(library);
            return thumbnailPath;
        }

        var key = BuildKey(library, record);

        // 同一条记录可能被同时请求多次；实际工作只执行一次。
        var candidate = new Lazy<Task<string?>>(
            () => GenerateAsync(library, record, mediaPath, cancellationToken),
            LazyThreadSafetyMode.ExecutionAndPublication);

        var pending = _inFlight.GetOrAdd(key, candidate);

        if (ReferenceEquals(pending, candidate))
        {
            // 共享任务一完成就会移除该条目，因此提前放弃的调用方不会让下一个调用方再跑一遍。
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
        while (true)
        {
            // 正向该文件播放时先等待，播放暂停或结束后再生成；随后取得串行化锁，
            // 保证整个服务同一时刻只生成一张缩略图（包括 ffmpeg 回退）。
            await _playbackCoordinator
                .WaitWhilePlayingAsync(mediaPath, cancellationToken)
                .ConfigureAwait(false);
            await _generationGate.WaitAsync(cancellationToken).ConfigureAwait(false);

            try
            {
                if (_playbackCoordinator.IsPlaying(mediaPath))
                {
                    // 等待锁期间可能又开始了播放；释放锁后重新等待。
                    continue;
                }

                return await GenerateCoreSerializedAsync(library, record, mediaPath, cancellationToken)
                    .ConfigureAwait(false);
            }
            finally
            {
                _generationGate.Release();
            }
        }
    }

    private async Task<string?> GenerateCoreSerializedAsync(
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

                // 缩略图会立即出现；写了一半的文件永远不会暴露出来。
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
            // 缓存保持原样；下一次请求再重试。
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

    /// <summary>报告媒体文件已缓存的缩略图是否可以复用。</summary>
    private enum CacheStatus
    {
        /// <summary>媒体文件本身已不存在；无法显示缩略图。</summary>
        MediaMissing,

        /// <summary>缓存的缩略图是最新的。</summary>
        Fresh,

        /// <summary>媒体文件在缩略图生成之后被修改过。</summary>
        Stale
    }

    /// <summary>检查媒体文件及其缓存的缩略图；在工作线程上运行。</summary>
    private static CacheStatus CheckCache(string thumbnailPath, string mediaPath)
    {
        if (!File.Exists(mediaPath))
        {
            return CacheStatus.MediaMissing;
        }

        return IsFresh(thumbnailPath, mediaPath) ? CacheStatus.Fresh : CacheStatus.Stale;
    }

    /// <summary>
    /// 当缓存的缩略图比媒体文件更新时返回 true。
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
            // 临时文件会在下一次运行时被删除。
        }
    }
}
