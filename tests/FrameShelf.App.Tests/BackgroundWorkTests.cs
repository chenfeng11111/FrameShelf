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

        // A dedicated thread stands in for the UI thread: it waits for the result, so it cannot be the
        // thread that runs the operation.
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

        // One disk head serves the database and the media files, so the operations never overlap.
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