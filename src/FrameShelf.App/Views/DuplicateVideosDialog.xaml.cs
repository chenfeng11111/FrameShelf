using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Threading;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class DuplicateVideosDialog : Window
{
    /// <summary>Rows that were realized below the viewport and still wait for their thumbnail.</summary>
    private readonly List<DuplicateItemViewModel> _pendingThumbnails = [];

    private readonly Dictionary<DuplicateItemViewModel, FrameworkElement> _rows = [];

    public DuplicateVideosDialog() => InitializeComponent();

    /// <summary>
    /// Share of the dialog width taken by the preview. Both columns are proportional, so the
    /// splitter stores the split it produced in their star weights; the dialog service puts the
    /// share back when the window is opened again, which is what keeps the divider where the user
    /// left it - also after a restart.
    /// </summary>
    public double PreviewColumnRatio
    {
        get
        {
            var total = ResultColumn.Width.Value + PreviewColumn.Width.Value;

            return total > 0
                ? Math.Clamp(
                    PreviewColumn.Width.Value / total,
                    AppSettings.MinDuplicatePreviewRatio,
                    AppSettings.MaxDuplicatePreviewRatio)
                : AppSettings.DefaultDuplicatePreviewRatio;
        }

        set
        {
            var ratio = Math.Clamp(
                double.IsFinite(value) ? value : AppSettings.DefaultDuplicatePreviewRatio,
                AppSettings.MinDuplicatePreviewRatio,
                AppSettings.MaxDuplicatePreviewRatio);

            ResultColumn.Width = new GridLength(1 - ratio, GridUnitType.Star);
            PreviewColumn.Width = new GridLength(ratio, GridUnitType.Star);
        }
    }

    private DuplicateVideosDialogViewModel? ViewModel => DataContext as DuplicateVideosDialogViewModel;

    /// <summary>
    /// Asks for the thumbnail when a row becomes visible. The rows of the result are not virtualized,
    /// so a row that is realized below the viewport would generate a thumbnail the user never looks
    /// at; those wait for <see cref="ResultScroll_ScrollChanged"/> instead. The thumbnail itself comes
    /// from the same pipeline (and the same cache) as the cards of the browser.
    /// </summary>
    private void Row_Loaded(object sender, RoutedEventArgs e)
    {
        if (sender is not FrameworkElement { DataContext: DuplicateItemViewModel item } row)
        {
            return;
        }

        _rows[item] = row;

        if (IsInViewport(row))
        {
            LoadThumbnail(item);
        }
        else
        {
            _pendingThumbnails.Add(item);
        }
    }

    private void ResultScroll_ScrollChanged(object sender, ScrollChangedEventArgs e) => FlushPendingThumbnails();

    /// <summary>
    /// Loads the thumbnails of the pending rows that are inside the viewport now. Rows report
    /// themselves in <see cref="Row_Loaded"/>; the ones that were realized before the list had a
    /// viewport height (the first layout) are flushed here once the layout is ready.
    /// </summary>
    private void FlushPendingThumbnails()
    {
        if (_pendingThumbnails.Count == 0)
        {
            return;
        }

        for (var index = _pendingThumbnails.Count - 1; index >= 0; index--)
        {
            var item = _pendingThumbnails[index];

            if (!_rows.TryGetValue(item, out var row) || !row.IsVisible)
            {
                _pendingThumbnails.RemoveAt(index);
                continue;
            }

            if (!IsInViewport(row))
            {
                continue;
            }

            _pendingThumbnails.RemoveAt(index);
            LoadThumbnail(item);
        }
    }

    private void Window_Loaded(object sender, RoutedEventArgs e) =>
        // Deferred: at Loaded time the scroll viewer has not necessarily measured its viewport yet.
        Dispatcher.BeginInvoke(DispatcherPriority.Loaded, new Action(FlushPendingThumbnails));

    private bool IsInViewport(FrameworkElement row)
    {
        if (!row.IsDescendantOf(ResultScroll) || ResultScroll.ViewportHeight <= 0)
        {
            return false;
        }

        try
        {
            var top = row.TransformToAncestor(ResultScroll).Transform(new Point(0, 0)).Y;

            return top + row.ActualHeight >= 0 && top <= ResultScroll.ViewportHeight;
        }
        catch (InvalidOperationException)
        {
            // The row left the visual tree between the layout and this check.
            return false;
        }
    }

    private void LoadThumbnail(DuplicateItemViewModel item)
    {
        if (ViewModel is { } viewModel)
        {
            _ = viewModel.LoadThumbnailAsync(item);
        }
    }

    private void Row_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (sender is not FrameworkElement { DataContext: DuplicateItemViewModel item } || ViewModel is not { } viewModel)
        {
            return;
        }

        var modifiers = Keyboard.Modifiers;
        viewModel.HandleRowClick(
            item,
            (modifiers & ModifierKeys.Control) == ModifierKeys.Control,
            (modifiers & ModifierKeys.Shift) == ModifierKeys.Shift);

        if (e.ClickCount != 2)
        {
            return;
        }

        // Same as a double click on a card in the browser: hand the file to the default program.
        viewModel.OpenExternalCommand.Execute(null);
        e.Handled = true;
    }

    private void Window_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        var viewModel = ViewModel;

        if (viewModel is null)
        {
            return;
        }

        if (e.Key == Key.Escape)
        {
            viewModel.CloseCommand.Execute(null);
            e.Handled = true;
            return;
        }

        // A drop-down or a text box keeps its own keys; only the result list navigates the preview.
        if (Keyboard.FocusedElement is TextBoxBase or ComboBox)
        {
            return;
        }

        switch (e.Key)
        {
            case Key.Up:
                e.Handled = viewModel.MoveSelection(-1);
                break;

            case Key.Down:
                e.Handled = viewModel.MoveSelection(1);
                break;

            case Key.Left:
                viewModel.Preview.SeekBy(-PreviewViewModel.SeekStepSeconds);
                e.Handled = true;
                break;

            case Key.Right:
                viewModel.Preview.SeekBy(PreviewViewModel.SeekStepSeconds);
                e.Handled = true;
                break;

            case Key.Space:
                // A focused button would be clicked by the space bar; leave that to the button.
                if (Keyboard.FocusedElement is ButtonBase)
                {
                    return;
                }

                viewModel.Preview.TogglePlayCommand.Execute(null);
                e.Handled = true;
                break;
        }
    }
}
