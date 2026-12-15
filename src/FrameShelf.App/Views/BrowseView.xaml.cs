using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using FrameShelf.App.Helpers;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class BrowseView : UserControl
{
    /// <summary>WPF 将一格滚轮上报为 <see cref="MouseWheelEventArgs.Delta"/> 的 120 个单位。</summary>
    private const int WheelDeltaPerRow = 120;

    private BrowseViewModel? _browse;

    /// <summary>尚未凑成一行的滚轮增量，取值范围在 -119 到 119 之间。</summary>
    private int _wheelDelta;

    /// <summary>当前位于列表上方的拖放操作所携带的外部路径。</summary>
    private IReadOnlyList<string> _droppedPaths = [];

    /// <summary>在列表内结束的拖放操作发出最后一个事件后，稍等片刻再隐藏拖放提示。</summary>
    private readonly DispatcherTimer _dropHintTimer = new() { Interval = TimeSpan.FromMilliseconds(150) };

    public BrowseView()
    {
        InitializeComponent();
        DataContextChanged += OnDataContextChanged;
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;

        _dropHintTimer.Tick += (_, _) => ResetDrop();
    }

    private void OnLoaded(object sender, RoutedEventArgs e) =>
        UpdateViewportWidth();

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _dropHintTimer.Stop();
        ResetDrop();

        if (_browse is not null)
        {
            _browse.ScrollToRowRequested -= OnScrollToRowRequested;
        }
    }

    private void OnDataContextChanged(object sender, DependencyPropertyChangedEventArgs e)
    {
        if (_browse is not null)
        {
            _browse.ScrollToRowRequested -= OnScrollToRowRequested;
        }

        _browse = DataContext as BrowseViewModel;

        if (_browse is not null)
        {
            _browse.ScrollToRowRequested += OnScrollToRowRequested;
        }
    }

    /// <summary>
    /// 在列表重建之后把请求的行重新放回顶部。重建会丢弃所有行容器，而在测量新行时 WPF 会把
    /// 视口算得比实际更高，于是它会将近乎滚到底部的列表偏移量压缩到一个更小的上限。视口恢复后
    /// 这个压缩并不会被撤销，表现为每次删除或重命名文件时滚动条都会往前跳一格；在布局过程
    /// 结束后再应用一次该行，列表就会停留在用户离开时的位置。
    /// </summary>
    private void OnScrollToRowRequested(int row)
    {
        if (_browse is null || row < 0)
        {
            return;
        }

        Dispatcher.BeginInvoke(
            new Action(() =>
            {
                if (FindScrollViewer(RowList) is not { } scrollViewer)
                {
                    return;
                }

                // 已开启 CanContentScroll，因此偏移量以行计数。当新列表比之前更短时，
                // 滚动视图会把该行强制修正为最后一个仍能完整显示的行。
                if (Math.Abs(scrollViewer.VerticalOffset - row) > 0.01)
                {
                    scrollViewer.ScrollToVerticalOffset(row);
                }
            }),
            DispatcherPriority.Loaded);
    }

    private void RowList_SizeChanged(object sender, SizeChangedEventArgs e) =>
        UpdateViewportWidth();

    private void UpdateViewportWidth()
    {
        if (_browse is null)
        {
            return;
        }

        // 为列表内边距和垂直滚动条预留空间。
        _browse.UpdateViewportWidth(Math.Max(0, RowList.ActualWidth - 44));
    }

    private void RowList_ScrollChanged(object sender, ScrollChangedEventArgs e)
    {
        if (_browse is null)
        {
            return;
        }

        // CanContentScroll 为 true，因此 VerticalOffset 以行而不是像素计数。
        var topRow = Math.Max(0, (int)Math.Round(e.VerticalOffset));
        _browse.SetTopRow(topRow);
    }

    private void RowList_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (_browse is null)
        {
            return;
        }

        var control = (Keyboard.Modifiers & ModifierKeys.Control) != 0;
        var shift = (Keyboard.Modifiers & ModifierKeys.Shift) != 0;

        if (_browse.HandleKey(e.Key, control, shift))
        {
            e.Handled = true;
        }
    }

    private void RowList_PreviewMouseWheel(object sender, MouseWheelEventArgs e)
    {
        if (_browse is null)
        {
            return;
        }

        if ((Keyboard.Modifiers & ModifierKeys.Control) != 0)
        {
            if (e.Delta > 0)
            {
                _browse.ZoomIn();
            }
            else
            {
                _browse.ZoomOut();
            }

            e.Handled = true;
            return;
        }

        // 列表默认的滚动步长取自 SystemParameters.WheelScrollLines，在默认的 Windows 安装中
        // 为三行。这里改为每格滚轮恰好移动一行，因此滚轮总是停在行的边界上。
        ScrollRows(e.Delta);
        e.Handled = true;
    }

    /// <summary>
    /// 按整行滚动行列表。一格滚轮是 120 个单位，而精密触摸板会连续发送更小的增量：余数会在
    /// 多个事件之间累积，因此快速滑动仍然按比例移动；改变方向时从零重新开始，而不会把剩余的
    /// 增量反向消耗掉。
    /// </summary>
    private void ScrollRows(int delta)
    {
        if (Math.Sign(delta) != Math.Sign(_wheelDelta))
        {
            _wheelDelta = 0;
        }

        _wheelDelta += delta;

        var rows = _wheelDelta / WheelDeltaPerRow;

        if (rows == 0)
        {
            return;
        }

        _wheelDelta -= rows * WheelDeltaPerRow;

        if (FindScrollViewer(RowList) is not { } scrollViewer)
        {
            return;
        }

        // 正增量表示滚轮向上滚，即朝列表开头移动，方向与默认的 ListBox 一致。已开启
        // CanContentScroll，因此 VerticalOffset 以行计数，ScrollableHeight 是最后一个可滚动行的
        // 索引。
        var offset = Math.Clamp(
            scrollViewer.VerticalOffset - rows,
            0,
            scrollViewer.ScrollableHeight);

        if (offset != scrollViewer.VerticalOffset)
        {
            scrollViewer.ScrollToVerticalOffset(offset);
        }
    }

    private static ScrollViewer? FindScrollViewer(DependencyObject root)
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(root); index++)
        {
            var child = VisualTreeHelper.GetChild(root, index);

            if (child is ScrollViewer viewer)
            {
                return viewer;
            }

            if (FindScrollViewer(child) is { } nested)
            {
                return nested;
            }
        }

        return null;
    }

    private void Card_Loaded(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement element
            && element.DataContext is MediaItemViewModel item)
        {
            _browse?.RequestThumbnail(item);
        }
    }

    private void Card_Unloaded(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement element
            && element.DataContext is MediaItemViewModel item)
        {
            _browse?.ReleaseThumbnail(item);
        }
    }

    /// <summary>
    /// 从应用外部拖入的文件会导入到文件夹树中选中的文件夹。拖放负载在拖放进入列表时读取，
    /// 这样在卡片上方拖动时，不必在每次鼠标移动时都重新读取每个被拖入路径的文件状态。
    /// </summary>
    private void DropArea_DragEnter(object sender, DragEventArgs e)
    {
        _droppedPaths = BrowseDropRules.AcceptedPaths(GetDroppedPaths(e));
        ApplyDropState(e);
    }

    private void DropArea_DragOver(object sender, DragEventArgs e) => ApplyDropState(e);

    // 当指针在列表与其中的卡片之间移动时，WPF 会先触发 DragLeave 再触发 DragEnter；而用 Esc
    // 取消的拖放只会发出 DragLeave，之后没有任何后续事件。因此提示不在当下隐藏，而是稍后隐藏，
    // 并且任何后续的拖放事件都会取消这次隐藏。
    private void DropArea_DragLeave(object sender, DragEventArgs e) => _dropHintTimer.Start();

    private void DropArea_Drop(object sender, DragEventArgs e)
    {
        e.Handled = true;
        ResetDrop();

        // 拖放本身会重新读取一次负载；在 DragEnter 时记住的路径只用于决定是否显示提示。
        var accepted = BrowseDropRules.AcceptedPaths(GetDroppedPaths(e));
        var browse = _browse;
        var acceptedDrop = browse is { HasLibrary: true } && accepted.Count > 0;

        e.Effects = acceptedDrop ? DragDropEffects.Copy : DragDropEffects.None;

        if (!acceptedDrop)
        {
            return;
        }

        // 此时仍处在来源窗口（例如资源管理器）的 DoDragDrop 调用栈中，来源窗口仍是前台窗口。
        // 如果同步打开导入弹窗，拖放要等弹窗关闭才会结束，来源窗口会一直压在弹窗上面。
        // 因此先让 Drop 回调返回、等拖放彻底结束后，再在下一轮消息中把主窗口提到最上层并打开弹窗。
        Dispatcher.BeginInvoke(
            new Action(() =>
            {
                WindowActivation.BringToFront(Window.GetWindow(this));
                browse!.HandleDrop(accepted);
            }),
            DispatcherPriority.Background);
    }

    private void ApplyDropState(DragEventArgs e)
    {
        var accepts = _browse is { HasLibrary: true } && _droppedPaths.Count > 0;

        e.Effects = accepts ? DragDropEffects.Copy : DragDropEffects.None;
        e.Handled = true;

        if (!accepts)
        {
            ResetDrop();
            return;
        }

        _dropHintTimer.Stop();
        DropOverlay.Visibility = Visibility.Visible;
    }

    private void ResetDrop()
    {
        _dropHintTimer.Stop();
        _droppedPaths = [];
        DropOverlay.Visibility = Visibility.Collapsed;
    }

    private static IReadOnlyList<string> GetDroppedPaths(DragEventArgs e)
    {
        if (!e.Data.GetDataPresent(DataFormats.FileDrop))
        {
            return [];
        }

        return e.Data.GetData(DataFormats.FileDrop) as string[] ?? [];
    }

    private void Card_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (_browse is null
            || sender is not FrameworkElement element
            || element.DataContext is not MediaItemViewModel item)
        {
            return;
        }

        RowList.Focus();

        var control = (Keyboard.Modifiers & ModifierKeys.Control) != 0;
        var shift = (Keyboard.Modifiers & ModifierKeys.Shift) != 0;

        if (e.ClickCount == 2)
        {
            _browse.HandleItemClick(item, control: false, shift: false);
            _browse.HandleKey(Key.Enter, control: false, shift: false);
        }
        else
        {
            _browse.HandleItemClick(item, control, shift);
        }

        e.Handled = true;
    }
}
