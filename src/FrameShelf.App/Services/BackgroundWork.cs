namespace FrameShelf.App.Services;

/// <summary>
/// Runs database and file work on a worker thread, one operation at a time.
/// </summary>
/// <remarks>
/// <para>
/// <c>Microsoft.Data.Sqlite</c> only looks asynchronous: every command runs on the calling thread and
/// returns an already completed task. Awaiting such a task on the UI thread therefore performs the
/// whole query — including the reads from the library database — on the UI thread, and because the
/// dispatch never yields, the window is frozen for as long as the disk needs. Routing every operation
/// through this class moves it to the thread pool, so waiting for the disk no longer stops rendering
/// or input.
/// </para>
/// <para>
/// Operations are also serialized: a single disk head serves the library database, the media files and
/// the thumbnail cache, and letting several readers and writers run at once only adds seeks. One
/// operation at a time keeps every single one of them short, which is what a mechanical disk needs.
/// </para>
/// </remarks>
internal sealed class BackgroundWork
{
    private readonly SemaphoreSlim _gate = new(1, 1);

    /// <summary>Runs an operation that returns a value on a worker thread.</summary>
    public Task<T> RunAsync<T>(
        Func<CancellationToken, Task<T>> operation,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(operation);

        return RunCoreAsync(operation, cancellationToken);
    }

    /// <summary>Runs an operation on a worker thread.</summary>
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
        // An uncontended wait completes synchronously, so the caller may still be the UI thread here;
        // Task.Run is what actually moves the work away from it. When the gate was contended the
        // continuation already runs on the pool and the extra hop is negligible.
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
