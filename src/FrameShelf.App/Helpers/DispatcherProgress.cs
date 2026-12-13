using System.Windows.Threading;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 按顺序把进度报告投递到 UI 线程，并在发起报告的调用返回之前完成投递。
/// </summary>
/// <remarks>
/// <see cref="Progress{T}"/> 会异步投递其报告。因此工作线程末尾发出的一条报告，可能在操作
/// 已经完成时仍滞留在调度器队列中，并把它的文字画到刚被重置的状态栏上。在这里等待处理程序
/// 执行，可以让调用方在清理时看到最后一条报告；对于报告速度快于 UI 重绘速度的慢速操作，
/// 也能保持报告的顺序。
/// </remarks>
internal sealed class DispatcherProgress<T> : IProgress<T>
{
    private readonly Dispatcher _dispatcher;
    private readonly Action<T> _handler;

    /// <summary>创建一个中转器，在当前调度器上运行 <paramref name="handler"/>。</summary>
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
            // 操作正在等待工作线程，因此调度器可以自由运行处理程序；在这里等待只会让工作线程
            // 花掉一次文本更新所需的时间。
            _dispatcher.Invoke(() => _handler(value));
        }
        catch (Exception exception) when (exception is InvalidOperationException or TaskCanceledException)
        {
            // 窗口及其调度器正在关闭；操作也在被取消。
        }
    }
}