using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary><see cref="MetadataIndexer"/> 一次运行的进度。</summary>
/// <param name="Total">运行开始时该文件夹中没有元数据的视频数量。</param>
/// <param name="Completed">目前已分析的视频数量；包含没有取得任何结果的视频。</param>
/// <param name="Indexed">其中得到了可用时长的视频数量。</param>
public readonly record struct MetadataIndexProgress(int Total, int Completed, int Indexed);

/// <summary>
/// 在后台读取一个文件夹中视频的技术元数据，让用户正在浏览的视频也有已知的时长，
/// 而不只是曾经被选中过的那些视频。
/// </summary>
/// <remarks>
/// <para>
/// 详情面板只分析选中的文件，因此从未逐个文件浏览过的资源库根本没有时长，
/// 按时长排序时每个视频都会退回按文件名排序。这个索引器会逐个文件地遍历
/// 用户所选文件夹中的视频，并把结果存入资源库数据库。它绝不会读取该文件夹之外的
/// 内容：像「全部媒体」这样的汇总视图没有自己的文件夹，因此不会为它
/// 读取任何内容。何时运行由调用方决定：只有列表按时长排序时，
/// 浏览区才会请求某个文件夹。
/// </para>
/// <para>
/// 一次只处理一个文件，并在文件之间短暂停顿，可以让磁盘仍能被其他操作正常使用。
/// 这在机械硬盘上很重要：视频的文件头与上一个读取者的位置相隔若干次寻道，
/// 同时运行多个分析只会让队列中多出更多寻道。
/// </para>
/// <para>
/// 文件缺失的视频会一直处于待处理状态，因此文件恢复后它会被重新处理。
/// 已分析但没有得到可用时长的视频会以一条空的元数据记录保存下来：这条记录
/// 就是本次尝试的凭据，可以避免同一个损坏的文件在每次启动时都被重新读取。
/// </para>
/// </remarks>
public sealed class MetadataIndexer : IDisposable
{
    /// <summary>每次往返数据库取出的视频数量。</summary>
    private const int BatchSize = 24;

    /// <summary>两个文件之间的停顿，好让其他读取者仍能分到应有的磁盘份额。</summary>
    private static readonly TimeSpan PauseBetweenFiles = TimeSpan.FromMilliseconds(10);

    private readonly Library _library;
    private readonly ILibraryStore _store;
    private readonly IMetadataService _metadata;
    private readonly MediaPlaybackCoordinator _playbackCoordinator;
    private readonly SynchronizationContext? _context;
    private readonly object _sync = new();

    private Task _run = Task.CompletedTask;
    private CancellationTokenSource? _runCancellation;
    private MediaQuery? _pendingScope;
    private bool _disposed;

    /// <summary>为一个已打开的资源库创建索引器。</summary>
    public MetadataIndexer(
        Library library,
        ILibraryStore store,
        IMetadataService metadata,
        MediaPlaybackCoordinator? playbackCoordinator = null)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _metadata = metadata ?? throw new ArgumentNullException(nameof(metadata));
        _playbackCoordinator = playbackCoordinator ?? new MediaPlaybackCoordinator();

        // 进度在创建索引器的线程（UI 线程）上报告，这样绑定就不必再做线程封送。
        // 没有同步上下文时（测试中）事件会直接就地触发。
        _context = SynchronizationContext.Current;
    }

    /// <summary>每分析一个视频就触发一次；存在创建线程时在创建线程上触发。</summary>
    public event EventHandler<MetadataIndexProgress>? Progressed;

    /// <summary>
    /// 在一次运行结束时触发，无论它是正常完成、被停止还是失败。参数中包含该次运行的
    /// 总计，因此监听者可以判断是否真的测到了任何内容。
    /// </summary>
    public event EventHandler<MetadataIndexProgress>? Finished;

    /// <summary>
    /// 开始（或重新指定）针对 <paramref name="scope"/> 中视频的后台遍历，该范围就是
    /// 用户选中的文件夹。该文件夹之外的内容绝不会被读取。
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
                // 正在运行的循环会在下一轮迭代时切换到新文件夹。
                _pendingScope = scope;
                return;
            }

            // 没有正在运行的循环，或者上一个循环只是在 Stop() 之后收尾：本次请求在这里直接处理。
            _pendingScope = null;
            var cancellation = new CancellationTokenSource();
            _runCancellation = cancellation;
            _run = RunAsync(scope, cancellation);
        }
    }

    /// <summary>
    /// 停止当前运行；尚未读取的内容会保持待处理状态，留待下一次请求。之后调用
    /// <see cref="Request"/> 会启动新的运行。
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

        // 取消令牌源的释放由该次运行自己负责；这里只需要取消。
        cancellation?.Cancel();
    }

    /// <summary>当前运行结束时完成，包括它仍在排队中的各个批次。</summary>
    public Task WaitForIdleAsync()
    {
        lock (_sync)
        {
            return _run;
        }
    }

    /// <summary>彻底停止运行；之后就可以关闭资源库了。</summary>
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

            // 游标按媒体 id 前进，因此需要留到以后再处理的文件不会在同一次运行中被再次读取，
            // 也绝不会挡住它后面的记录。
            var cursor = 0L;

            while (true)
            {
                token.ThrowIfCancellationRequested();

                var requested = TakeScope();

                if (requested is not null && !IsSameScope(requested, scope))
                {
                    // 打开了另一个文件夹：这个文件夹剩下的部分不再需要处理。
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
                        // 打开了另一个文件夹；外层循环会立即切换过去，
                        // 而不是把本批次剩余的部分做完。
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
            // 文件夹已切换、又显示了整个资源库，或者资源库已被关闭。
        }
        catch (Exception)
        {
            // 读取资源库只是尽力而为；剩下的内容会由下一次请求接手处理。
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
    /// 分析一个视频并保存结果。找到时长时返回 true。
    /// </summary>
    private Task<bool> IndexAsync(MediaRecord record, CancellationToken cancellationToken) =>
        VideoDurationReader.EnsureMetadataAsync(
            record,
            _library,
            _store,
            _metadata,
            cancellationToken,
            _playbackCoordinator);

    private MediaQuery? TakeScope()
    {
        lock (_sync)
        {
            var scope = _pendingScope;
            _pendingScope = null;
            return scope;
        }
    }

    /// <summary>当存在等待处理的另一个文件夹请求时为 true。</summary>
    private bool IsScopeStale(MediaQuery scope)
    {
        lock (_sync)
        {
            return _pendingScope is { } pending && !IsSameScope(pending, scope);
        }
    }

    /// <summary>两个范围选中相同的媒体文件时，它们就是同一个文件夹。</summary>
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