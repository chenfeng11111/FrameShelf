using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Loads thumbnails with bounded concurrency and a bounded LRU cache of decoded, frozen images.
/// Requests may come from cards that are scrolled into view and are cancelled when the library closes.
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

    /// <summary>Creates a loader that asks the given service for thumbnails.</summary>
    public ThumbnailLoader(IThumbnailService thumbnailService)
    {
        _thumbnailService = thumbnailService ?? throw new ArgumentNullException(nameof(thumbnailService));
    }

    /// <summary>
    /// Returns the thumbnail for a record, or null when none can be produced.
    /// Failures are remembered so the service is not asked again for the same record.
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

    /// <summary>Cancels pending requests and drops every cached image. Called when the library changes.</summary>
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
