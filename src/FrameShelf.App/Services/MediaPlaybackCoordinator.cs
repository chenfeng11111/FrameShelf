using System.IO;

namespace FrameShelf.App.Services;

/// <summary>
/// 协调预览播放与其他会读取同一媒体文件的后台任务（缩略图生成、元数据读取）。
/// 播放期间，针对该文件的后台读取会等待播放暂停、结束、出错或切换到其他媒体后再继续，
/// 避免慢速磁盘上播放与后台读取互相争抢带宽与寻道。
/// </summary>
public sealed class MediaPlaybackCoordinator
{
    private readonly object _sync = new();
    private readonly Dictionary<string, int> _playing = new(StringComparer.OrdinalIgnoreCase);
    private readonly List<Waiter> _waiters = [];

    /// <summary>该文件当前是否有预览正在播放。</summary>
    public bool IsPlaying(string path)
    {
        if (string.IsNullOrWhiteSpace(path))
        {
            return false;
        }

        var key = NormalizePath(path);

        lock (_sync)
        {
            return _playing.ContainsKey(key);
        }
    }

    /// <summary>
    /// 标记开始播放某个文件；重复调用会累加计数。释放返回值即结束这一次播放占用。
    /// </summary>
    public IDisposable BeginPlayback(string path)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(path);

        var key = NormalizePath(path);

        lock (_sync)
        {
            _playing.TryGetValue(key, out var count);
            _playing[key] = count + 1;
        }

        return new PlaybackLease(this, key);
    }

    /// <summary>
    /// 等待指定文件不再处于播放状态。若当前没有在播放则立即完成；
    /// <paramref name="cancellationToken"/> 取消时抛出 <see cref="OperationCanceledException"/>。
    /// </summary>
    public async Task WaitWhilePlayingAsync(string path, CancellationToken cancellationToken = default)
    {
        if (string.IsNullOrWhiteSpace(path))
        {
            return;
        }

        var key = NormalizePath(path);
        cancellationToken.ThrowIfCancellationRequested();

        while (true)
        {
            TaskCompletionSource? waiter = null;

            lock (_sync)
            {
                if (!_playing.ContainsKey(key))
                {
                    return;
                }

                waiter = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                _waiters.Add(new Waiter(key, waiter));
            }

            try
            {
                await waiter.Task.WaitAsync(cancellationToken).ConfigureAwait(false);
            }
            finally
            {
                lock (_sync)
                {
                    _waiters.RemoveAll(candidate => ReferenceEquals(candidate.Completion, waiter));
                }
            }
        }
    }

    private void EndPlayback(string key)
    {
        List<Waiter>? completed = null;

        lock (_sync)
        {
            if (!_playing.TryGetValue(key, out var count))
            {
                return;
            }

            if (count > 1)
            {
                _playing[key] = count - 1;
                return;
            }

            _playing.Remove(key);

            for (var index = _waiters.Count - 1; index >= 0; index--)
            {
                if (string.Equals(_waiters[index].Path, key, StringComparison.OrdinalIgnoreCase))
                {
                    completed ??= [];
                    completed.Add(_waiters[index]);
                    _waiters.RemoveAt(index);
                }
            }
        }

        if (completed is null)
        {
            return;
        }

        foreach (var waiter in completed)
        {
            waiter.Completion.TrySetResult();
        }
    }

    private static string NormalizePath(string path)
    {
        var trimmed = path.Trim();

        try
        {
            return Path.GetFullPath(trimmed);
        }
        catch (Exception exception) when (exception is ArgumentException or NotSupportedException or PathTooLongException)
        {
            return trimmed;
        }
    }

    private readonly record struct Waiter(string Path, TaskCompletionSource Completion);

    private sealed class PlaybackLease : IDisposable
    {
        private MediaPlaybackCoordinator? _owner;
        private readonly string _key;

        public PlaybackLease(MediaPlaybackCoordinator owner, string key)
        {
            _owner = owner;
            _key = key;
        }

        public void Dispose()
        {
            var owner = Interlocked.Exchange(ref _owner, null);
            owner?.EndPlayback(_key);
        }
    }
}
