using System.Collections.Concurrent;
using System.IO;

namespace FrameShelf.App.Services;

/// <summary>
/// 限制资源库内缓存的缩略图所占用的磁盘空间。当缓存超出上限时，优先删除最久未使用的缩略图。
/// 最后访问时间记录在缩略图文件本身上，因此这一顺序在重启、以及其它进程触及缓存之后依然有效。
/// </summary>
/// <remarks>
/// 每个缓存目录的大小在两次调用之间以内存方式跟踪，因此检查上限的开销很小；只有当确实需要
/// 清理、或大小仍然未知时，才会列出目录内容。
/// </remarks>
public sealed class ThumbnailCache
{
    /// <summary>
    /// 清理后留空的空间占上限的比例。若恰好清理到上限，之后每写入一张缩略图都要重新
    /// 列出整个目录。
    /// </summary>
    private const double TrimTargetRatio = 0.9;

    /// <summary>已记录的访问时间可复用多久，之后才重新写入文件。</summary>
    private static readonly TimeSpan AccessWriteInterval = TimeSpan.FromMinutes(1);

    private readonly ConcurrentDictionary<string, CacheUsage> _usages = new(StringComparer.OrdinalIgnoreCase);
    private readonly SemaphoreSlim _trimGate = new(1, 1);

    /// <summary>
    /// 记录某个缩略图被使用过，使它比无人查看的缩略图保留得更久。
    /// </summary>
    public void Touch(string thumbnailPath)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(thumbnailPath);

        try
        {
            var now = DateTime.UtcNow;

            if (now - File.GetLastAccessTimeUtc(thumbnailPath) < AccessWriteInterval)
            {
                return;
            }

            File.SetLastAccessTimeUtc(thumbnailPath, now);
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or ArgumentException
            or NotSupportedException)
        {
            // 访问时间写不进去，只会让该条目看起来更旧。
        }
    }

    /// <summary>记录新增或替换缩略图之后缓存字节数的变化。</summary>
    public void Track(string directory, long deltaBytes)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);

        if (_usages.TryGetValue(directory, out var usage))
        {
            usage.Add(deltaBytes);
        }
    }

    /// <summary>返回该目录的缓存当前占用的字节数。</summary>
    public long GetSize(string directory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);

        var size = ListEntries(directory).Sum(entry => entry.Length);
        GetUsage(directory).Set(size);
        return size;
    }

    /// <summary>
    /// 当缓存超过 <paramref name="limitBytes"/> 时删除最久未使用的缩略图。
    /// 返回删除的缩略图数量。
    /// </summary>
    /// <remarks>上限为零或更小表示不限制缓存大小。</remarks>
    public Task<int> EnforceLimitAsync(
        string directory,
        long limitBytes,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);

        if (limitBytes <= 0 || !NeedsTrim(directory, limitBytes))
        {
            return Task.FromResult(0);
        }

        // 列目录和删除都属于磁盘操作，绝不在调用方线程上执行。
        return Task.Run(
            async () =>
            {
                // 在本次调用排队期间，另一次调用发起的清理可能已经完成。
                if (!NeedsTrim(directory, limitBytes))
                {
                    return 0;
                }

                return await TrimAsync(directory, limitBytes, cancellationToken).ConfigureAwait(false);
            },
            cancellationToken);
    }

    /// <summary>
    /// 列出缓存内容并删除最久未使用的缩略图，直到总大小不超过 <paramref name="limitBytes"/>。
    /// 返回删除的缩略图数量。
    /// </summary>
    public async Task<int> TrimAsync(
        string directory,
        long limitBytes,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);

        if (limitBytes <= 0)
        {
            return 0;
        }

        await _trimGate.WaitAsync(cancellationToken).ConfigureAwait(false);

        try
        {
            var entries = ListEntries(directory);
            var usage = GetUsage(directory);
            var total = entries.Sum(entry => entry.Length);

            usage.Set(total);

            if (total <= limitBytes)
            {
                return 0;
            }

            var target = (long)(limitBytes * TrimTargetRatio);
            var deleted = 0;

            // 访问时间最旧的排在前面：最久无人查看的缩略图最先被删除。
            foreach (var entry in entries
                         .OrderBy(entry => entry.LastAccessUtc)
                         .ThenBy(entry => entry.Path, StringComparer.Ordinal))
            {
                if (total <= target)
                {
                    break;
                }

                cancellationToken.ThrowIfCancellationRequested();

                try
                {
                    File.Delete(entry.Path);
                    total -= entry.Length;
                    deleted++;
                }
                catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
                {
                    // 正在被使用的缩略图会留在缓存中；下次清理时再重试。
                }
            }

            usage.Set(total);
            return deleted;
        }
        finally
        {
            _trimGate.Release();
        }
    }

    private bool NeedsTrim(string directory, long limitBytes) =>
        !_usages.TryGetValue(directory, out var usage)
        || usage.Bytes is not { } size
        || size > limitBytes;

    private CacheUsage GetUsage(string directory) =>
        _usages.GetOrAdd(directory, static _ => new CacheUsage());

    private static List<CacheEntry> ListEntries(string directory)
    {
        var entries = new List<CacheEntry>();

        try
        {
            foreach (var file in new DirectoryInfo(directory).EnumerateFiles())
            {
                if (string.Equals(file.Extension, ".jpg", StringComparison.OrdinalIgnoreCase))
                {
                    entries.Add(new CacheEntry(file.FullName, file.Length, file.LastAccessTimeUtc));
                }
            }
        }
        catch (Exception exception) when (exception is DirectoryNotFoundException
            or IOException
            or UnauthorizedAccessException)
        {
            // 无法列出的缓存按空缓存处理。
        }

        return entries;
    }

    private sealed class CacheUsage
    {
        private readonly object _sync = new();
        private long? _bytes;

        public long? Bytes
        {
            get
            {
                lock (_sync)
                {
                    return _bytes;
                }
            }
        }

        public void Set(long bytes)
        {
            lock (_sync)
            {
                _bytes = bytes;
            }
        }

        public void Add(long delta)
        {
            lock (_sync)
            {
                if (_bytes is { } total)
                {
                    _bytes = Math.Max(0, total + delta);
                }
            }
        }
    }

    private readonly record struct CacheEntry(string Path, long Length, DateTime LastAccessUtc);
}
