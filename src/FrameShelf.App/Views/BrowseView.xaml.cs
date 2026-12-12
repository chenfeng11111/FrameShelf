using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class BrowseView : UserControl
{
    /// <summary>WPF reports one wheel notch as 120 units of <see cref="MouseWheelEventArgs.Delta"/>.</summary>
    private const int WheelDeltaPerRow = 120;

    private BrowseViewModel? _browse;

    /// <summary>Wheel delta that has not been turned into a row yet, between -119 and 119.</summary>
    private int _wheelDelta;

    /// <summary>External paths of the drag that is currently over the list.</summary>
    private IReadOnlyList<string> _droppedPaths = [];

    /// <summary>Hides the drop hint shortly after the last drag event of a drag that ended in the list.</summary>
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
    /// Puts the requested row back on top after the list was rebuilt. The rebuild drops every row
    /// container, and while the new rows are measured WPF counts a viewport that is taller than the
    /// real one, so it clamps the offset of a list scrolled near its end to a smaller maximum. That
    /// clamp is not undone when the viewport grows back, which shows up as the scroll bar stepping
    /// forward whenever a file is deleted or renamed; applying the row again after the layout pass
    /// keeps the list where the user left it.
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

                // CanContentScroll is on, so the offset counts rows. The scroll viewer coerces the
                // row to the last one that still fits when the new list is shorter than before.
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

        // Reserve room for the list padding and the vertical scroll bar.
        _browse.UpdateViewportWidth(Math.Max(0, RowList.ActualWidth - 44));
    }

    private void RowList_ScrollChanged(object sender, ScrollChangedEventArgs e)
    {
        if (_browse is null)
        {
            return;
        }

        // CanContentScroll is true, so VerticalOffset counts rows rather than pixels.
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

        // The default list step is SystemParameters.WheelScrollLines, three rows on a default
        // Windows install. The grid moves exactly one row per notch instead, so the wheel always
        // lands on a row boundary.
        ScrollRows(e.Delta);
        e.Handled = true;
    }

    /// <summary>
    /// Scrolls the row list by whole rows. One notch is 120 units, while precision touchpads send
    /// smaller deltas in quick succession: the remainder is carried between events so a fast flick
    /// still moves proportionally, and a direction change starts from zero rather than spending
    /// the leftover delta the other way.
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

        // A positive delta means the wheel turned up, which moves toward the start of the list, the
        // same direction as the default ListBox. CanContentScroll is on, so VerticalOffset counts
        // rows and ScrollableHeight is the index of the last scrollable row.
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
    /// Files dragged in from outside the application are imported into the folder selected in the
    /// tree. The payload is read when the drag enters the list, so that a drag over the cards does
    /// not stat every dropped path again for each mouse move.
    /// </summary>
    private void DropArea_DragEnter(object sender, DragEventArgs e)
    {
        _droppedPaths = BrowseDropRules.AcceptedPaths(GetDroppedPaths(e));
        ApplyDropState(e);
    }

    private void DropArea_DragOver(object sender, DragEventArgs e) => ApplyDropState(e);

    // WPF raises DragLeave followed by DragEnter while the pointer moves between the list and its
    // cards, and a drag cancelled with Esc sends DragLeave without any follow-up event at all. So
    // the hint is hidden a moment later instead of on the spot, and any further drag event cancels
    // that.
    private void DropArea_DragLeave(object sender, DragEventArgs e) => _dropHintTimer.Start();

    private void DropArea_Drop(object sender, DragEventArgs e)
    {
        e.Handled = true;
        ResetDrop();

        // The payload of the drop itself is read again; the paths remembered from DragEnter only
        // decide whether the hint is shown.
        var accepted = BrowseDropRules.AcceptedPaths(GetDroppedPaths(e));

        e.Effects = _browse is not null && _browse.HandleDrop(accepted)
            ? DragDropEffects.Copy
            : DragDropEffects.None;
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
