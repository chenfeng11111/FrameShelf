using System.Windows.Threading;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Delivers progress reports to the UI thread in order and before the reporting call returns.
/// </summary>
/// <remarks>
/// <see cref="Progress{T}"/> posts its reports asynchronously. A report made at the end of a worker
/// can therefore still sit in the dispatcher queue when the operation has already completed, and it
/// would paint its text over a status bar that was just reset. Waiting for the handler here makes the
/// last report the one the caller's cleanup sees, and keeps the order of the reports for a slow
/// operation that reports faster than the UI can repaint.
/// </remarks>
internal sealed class DispatcherProgress<T> : IProgress<T>
{
    private readonly Dispatcher _dispatcher;
    private readonly Action<T> _handler;

    /// <summary>Creates a relay that runs <paramref name="handler"/> on the current dispatcher.</summary>
    public DispatcherProgress(Action<T> handler)
    {
        _handler = handler ?? throw new ArgumentNullException(nameof(handler));
        _dispatcher = Dispatcher.CurrentDispatcher;
    }

    /// <inheritdoc />
    public void Report(T value)
    {
        if (_dispatcher.CheckAccess())
        {
            _handler(value);
            return;
        }

        try
        {
            // The operation awaits the worker, so the dispatcher is free to run the handler; waiting
            // here only costs the worker the time a text update takes.
            _dispatcher.Invoke(() => _handler(value));
        }
        catch (Exception exception) when (exception is InvalidOperationException or TaskCanceledException)
        {
            // The window and its dispatcher are shutting down; the operation is being cancelled too.
        }
    }
}