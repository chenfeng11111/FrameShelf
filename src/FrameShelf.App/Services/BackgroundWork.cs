namespace FrameShelf.App.Services;

/// <summary>
/// 在工作线程上执行数据库与文件操作，每次只执行一个操作。
/// </summary>
/// <remarks>
/// <para>
/// <c>Microsoft.Data.Sqlite</c> 只是看起来是异步的：每条命令都在调用线程上执行，
/// 并返回一个已完成的任务。因此在 UI 线程上等待这样的任务，会在 UI 线程上完成整个查询
/// （包括从资源库数据库读取数据），而由于调度从不主动让出，
/// 窗口会在磁盘所需的整段时间内卡死。把每个操作都经由本类调度，
/// 即可将其移到线程池上，于是等待磁盘不再阻塞渲染或输入。
/// </para>
/// <para>
/// 操作同时也是串行化的：同一个磁盘磁头要服务资源库数据库、媒体文件和缩略图缓存，
/// 让多个读取方和写入方同时运行只会增加寻道。一次只执行一个操作能让每个操作都保持简短，
/// 这正是机械硬盘所需要的。
/// </para>
/// </remarks>
internal sealed class BackgroundWork
{
    private readonly SemaphoreSlim _gate = new(1, 1);

    /// <summary>在工作线程上执行一个返回值的操作。</summary>
    public Task<T> RunAsync<T>(
        Func<CancellationToken, Task<T>> operation,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(operation);

        return RunCoreAsync(operation, cancellationToken);
    }

    /// <summary>在工作线程上执行一个操作。</summary>
    public Task RunAsync(
        Func<CancellationToken, Task> operation,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(operation);

        return RunCoreAsync(
            async token =>
            {
                await operation(token).ConfigureAwait(false);
                return true;
            },
            cancellationToken);
    }

    private async Task<T> RunCoreAsync<T>(
        Func<CancellationToken, Task<T>> operation,
        CancellationToken cancellationToken)
    {
        // 无争用的等待会同步完成，所以此时调用方可能仍在 UI 线程上；
        // 真正把工作移出 UI 线程的是 Task.Run。若等待时存在争用，
        // 续体已经在线程池上运行，多出的这一次跳转可以忽略不计。
        await _gate.WaitAsync(cancellationToken).ConfigureAwait(false);

        try
        {
            return await Task.Run(() => operation(cancellationToken), cancellationToken)
                .ConfigureAwait(false);
        }
        finally
        {
            _gate.Release();
        }
    }
}
