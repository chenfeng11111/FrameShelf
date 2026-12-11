using System.Collections.Concurrent;
using System.IO;

namespace FrameShelf.App.Services;

/// <summary>
/// Bounds the disk space used by the thumbnails cached inside a library. When the cache grows beyond
/// its limit the least recently used thumbnails are deleted first. The last access time is stored on
/// the thumbnail file itself, so the order survives restarts and other processes touching the cache.
/// </summary>
/// <remarks>
/// The size of each cache directory is tracked in memory between calls, so checking the limit is
/// cheap; the directory is only listed when a trim is actually needed or the size is unknown yet.
/// </remarks>
public sealed class ThumbnailCache
{
    /// <summary>
    /// Share of the limit a trim leaves free. Trimming exactly to the limit would list the whole
    /// directory again for every thumbnail written afterwards.
    /// </summary>
    private const double TrimTargetRatio = 0.9;

    /// <summary>How long the recorded access time is reused before it is written to the file again.</summary>
    private static readonly TimeSpan AccessWriteInterval = TimeSpan.FromMinutes(1);

    private readonly ConcurrentDictionary<string, CacheUsage> _usages = new(StringComparer.OrdinalIgnoreCase);
    private readonly SemaphoreSlim _trimGate = new(1, 1);

    /// <summary>
    /// Records that a thumbnail was used, so that it is kept longer than a thumbnail nobody looks at.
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
            // An access time that cannot be written only makes the entry look older.
        }
    }

    /// <summary>Records the change in cached bytes after a thumbnail was added or replaced.</summary>
    public void Track(string directory, long deltaBytes)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);

        if (_usages.TryGetValue(directory, out var usage))
        {
            usage.Add(deltaBytes);
        }
    }

    /// <summary>Returns the number of bytes currently held by the cache of the directory.</summary>
    public long GetSize(string directory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);

        var size = ListEntries(directory).Sum(entry => entry.Length);
        GetUsage(directory).Set(size);
        return size;
    }

    /// <summary>
    /// Deletes the least recently used thumbnails when the cache is larger than
    /// <paramref name="limitBytes"/>. Returns the number of deleted thumbnails.
    /// </summary>
    /// <remarks>A limit of zero or less means the cache is not bounded.</remarks>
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

        // The listing and the deletions are disk work and never run on the caller's thread.
        return Task.Run(
            async () =>
            {
                // A trim by another caller may have finished while this one was queued.
                if (!NeedsTrim(directory, limitBytes))
                {
                    return 0;
                }

                return await TrimAsync(directory, limitBytes, cancellationToken).ConfigureAwait(false);
            },
            cancellationToken);
    }

    /// <summary>
    /// Lists the cache and deletes the least recently used thumbnails until it fits into
    /// <paramref name="limitBytes"/>. Returns the number of deleted thumbnails.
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

            // Oldest access time first: the thumbnails nobody looked at for the longest time go away.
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
                    // A thumbnail that is in use stays in the cache; the next trim tries again.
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
            // A cache that cannot be listed is treated as empty.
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
