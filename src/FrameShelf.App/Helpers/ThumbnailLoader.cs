using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 以受限的并发加载缩略图，并用容量受限的 LRU 缓存保存已解码、已冻结的图像。
/// 请求可能来自滚动进入视野的卡片，并会在资源库关闭时被取消。
/// </summary>
public sealed class ThumbnailLoader : IDisposable
{
    private const int MaxConcurrency = 4;
    private const int MaxCacheEntries = 300;
    private const int DecodePixelWidth = 480;

    private readonly IThumbnailService _thumbnailService;
    private readonly SemaphoreSlim _gate = new(MaxConcurrency, MaxConcurrency);
    private readonly object _sync = new();
    private readonly Dictionary<string, ImageSource> _cache = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, LinkedListNode<string>> _cacheNodes = new(StringComparer.OrdinalIgnoreCase);
    private readonly LinkedList<string> _usage = new();
    private readonly HashSet<string> _withoutThumbnail = new(StringComparer.OrdinalIgnoreCase);
    private CancellationTokenSource _libraryCancellation = new();
    private bool _disposed;

    /// <summary>创建一个加载器，向给定服务请求缩略图。</summary>
    public ThumbnailLoader(IThumbnailService thumbnailService)
    {
        _thumbnailService = thumbnailService ?? throw new ArgumentNullException(nameof(thumbnailService));
    }

    /// <summary>
    /// 返回某条记录的缩略图；无法生成时返回 null。
    /// 失败会被记住，因此不会为同一条记录再次请求该服务。
    /// </summary>
    public async Task<ImageSource?> LoadAsync(
        Library library,
        MediaRecord record,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(record);

        var key = BuildKey(record);

        lock (_sync)
        {
            if (_cache.TryGetValue(key, out var cached))
            {
                Touch(key);
                return cached;
            }

            if (_withoutThumbnail.Contains(key))
            {
                return null;
            }
        }

        CancellationTokenSource linked;

        lock (_sync)
        {
            linked = CancellationTokenSource.CreateLinkedTokenSource(
                cancellationToken,
                _libraryCancellation.Token);
        }

        using (linked)
        {
            try
            {
                await _gate.WaitAsync(linked.Token).ConfigureAwait(false);

                try
                {
                    lock (_sync)
                    {
                        if (_cache.TryGetValue(key, out var cached))
                        {
                            Touch(key);
                            return cached;
                        }

                        if (_withoutThumbnail.Contains(key))
                        {
                            return null;
                        }
                    }

                    var thumbnailPath = await _thumbnailService
                        .GetThumbnailAsync(library, record, linked.Token)
                        .ConfigureAwait(false);

                    if (string.IsNullOrWhiteSpace(thumbnailPath) || !File.Exists(thumbnailPath))
                    {
                        RememberMissing(key);
                        return null;
                    }

                    var image = await Task.Run(() => LoadBitmap(thumbnailPath), linked.Token)
                        .ConfigureAwait(false);

                    if (image is null)
                    {
                        RememberMissing(key);
                        return null;
                    }

                    lock (_sync)
                    {
                        AddToCache(key, image);
                    }

                    return image;
                }
                finally
                {
                    _gate.Release();
                }
            }
            catch (OperationCanceledException)
            {
                return null;
            }
            catch (Exception)
            {
                RememberMissing(key);
                return null;
            }
        }
    }

    /// <summary>取消待处理的请求并丢弃所有已缓存的图像。资源库变化时调用。</summary>
    public void Reset()
    {
        CancellationTokenSource previous;

        lock (_sync)
        {
            previous = _libraryCancellation;
            _libraryCancellation = new CancellationTokenSource();
            _cache.Clear();
            _cacheNodes.Clear();
            _usage.Clear();
            _withoutThumbnail.Clear();
        }

        previous.Cancel();
        previous.Dispose();
    }

    /// <inheritdoc />
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;

        lock (_sync)
        {
            _libraryCancellation.Cancel();
            _libraryCancellation.Dispose();
            _cache.Clear();
            _cacheNodes.Clear();
            _usage.Clear();
            _withoutThumbnail.Clear();
        }

        _gate.Dispose();
    }

    private static string BuildKey(MediaRecord record) =>
        $"{(int)record.LocationKind}:{record.Id}:{record.StoredPath}";

    private static ImageSource? LoadBitmap(string path)
    {
        try
        {
            using var stream = new FileStream(
                path,
                FileMode.Open,
                FileAccess.Read,
                FileShare.ReadWrite | FileShare.Delete);

            var bitmap = new BitmapImage();
            bitmap.BeginInit();
            bitmap.CacheOption = BitmapCacheOption.OnLoad;
            bitmap.DecodePixelWidth = DecodePixelWidth;
            bitmap.StreamSource = stream;
            bitmap.EndInit();
            bitmap.Freeze();

            return bitmap;
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException
            or ArgumentException)
        {
            return null;
        }
    }

    private void RememberMissing(string key)
    {
        lock (_sync)
        {
            if (!_cache.ContainsKey(key))
            {
                _withoutThumbnail.Add(key);
            }
        }
    }

    private void AddToCache(string key, ImageSource image)
    {
        _cache[key] = image;

        if (_cacheNodes.TryGetValue(key, out var existing))
        {
            _usage.Remove(existing);
            _cacheNodes.Remove(key);
        }

        var node = _usage.AddFirst(key);
        _cacheNodes[key] = node;

        while (_cache.Count > MaxCacheEntries && _usage.Last is { } last)
        {
            _usage.RemoveLast();
            _cacheNodes.Remove(last.Value);
            _cache.Remove(last.Value);
        }
    }

    private void Touch(string key)
    {
        if (!_cacheNodes.TryGetValue(key, out var node))
        {
            return;
        }

        _usage.Remove(node);
        _usage.AddFirst(node);
    }
}
