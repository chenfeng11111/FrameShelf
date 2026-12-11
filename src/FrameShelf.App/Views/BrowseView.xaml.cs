using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class BrowseView : UserControl
{
    private BrowseViewModel? _browse;

    public BrowseView()
    {
        InitializeComponent();
        DataContextChanged += OnDataContextChanged;
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
    }

    private void OnLoaded(object sender, RoutedEventArgs e) =>
        UpdateViewportWidth();

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (_browse is not null)
        {
            _browse.ScrollToItemRequested -= OnScrollToItemRequested;
        }
    }

    private void OnDataContextChanged(object sender, DependencyPropertyChangedEventArgs e)
    {
        if (_browse is not null)
        {
            _browse.ScrollToItemRequested -= OnScrollToItemRequested;
        }

        _browse = DataContext as BrowseViewModel;

        if (_browse is not null)
        {
            _browse.ScrollToItemRequested += OnScrollToItemRequested;
        }
    }

    private void OnScrollToItemRequested(MediaItemViewModel item)
    {
        var browse = _browse;

        if (browse is null)
        {
            return;
        }

        Dispatcher.BeginInvoke(
            new Action(() =>
            {
                var index = browse.Items.IndexOf(item);

                if (index < 0)
                {
                    return;
                }

                var rowIndex = index / Math.Max(1, browse.ItemsPerRow);

                if (rowIndex >= 0 && rowIndex < browse.Rows.Count)
                {
                    RowList.ScrollIntoView(browse.Rows[rowIndex]);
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
        _browse.SetTopItemIndex(topRow * _browse.ItemsPerRow);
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
        if (_browse is null || (Keyboard.Modifiers & ModifierKeys.Control) == 0)
        {
            return;
        }

        if (e.Delta > 0)
        {
            _browse.ZoomIn();
        }
        else
        {
            _browse.ZoomOut();
        }

        e.Handled = true;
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
