using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class BackgroundWorkTests
{
    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(15);

    [Fact]
    public void RunsTheOperationOffTheCallingThread()
    {
        var work = new BackgroundWork();
        var callerThreadId = 0;
        var operationThreadId = 0;

        // 一个专用线程代替 UI 线程：它会等待结果，因此不可能
        // 是执行该操作的那个线程。
        var caller = new Thread(() =>
        {
            callerThreadId = Environment.CurrentManagedThreadId;
            operationThreadId = work
                .RunAsync(
                    _ => Task.FromResult(Environment.CurrentManagedThreadId),
                    CancellationToken.None)
                .GetAwaiter()
                .GetResult();
        });

        caller.Start();
        Assert.True(caller.Join(Timeout));

        Assert.NotEqual(0, operationThreadId);
        Assert.NotEqual(callerThreadId, operationThreadId);
    }

    [Fact]
    public async Task RunsOneOperationAtATime()
    {
        var work = new BackgroundWork();
        var running = 0;
        var observed = 0;

        var tasks = Enumerable.Range(0, 8)
            .Select(_ => work.RunAsync(
                async _ =>
                {
                    var current = Interlocked.Increment(ref running);
                    InterlockedMax(ref observed, current);

                    await Task.Delay(10);
                    Interlocked.Decrement(ref running);

                    return true;
                },
                CancellationToken.None))
            .ToList();

        await Task.WhenAll(tasks);

        // 一个磁盘磁头同时服务数据库和媒体文件，因此这些操作永远不会重叠。
        Assert.Equal(1, observed);
    }

    [Fact]
    public async Task CancellationIsObservedBeforeTheWorkStarts()
    {
        var work = new BackgroundWork();
        using var cancellation = new CancellationTokenSource();
        cancellation.Cancel();

        var ran = false;

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
            work.RunAsync(
                _ =>
                {
                    ran = true;
                    return Task.FromResult(true);
                },
                cancellation.Token));

        Assert.False(ran);
    }

    [Fact]
    public async Task FailuresReachTheCallerAndTheQueueKeepsWorking()
    {
        var work = new BackgroundWork();

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            work.RunAsync(_ => throw new InvalidOperationException("boom"), CancellationToken.None));

        Assert.Equal(42, await work.RunAsync(_ => Task.FromResult(42), CancellationToken.None));
    }

    private static void InterlockedMax(ref int target, int value)
    {
        int current;

        do
        {
            current = Volatile.Read(ref target);

            if (current >= value)
            {
                return;
            }
        }
        while (Interlocked.CompareExchange(ref target, value, current) != current);
    }
}