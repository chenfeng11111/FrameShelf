using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Views;

public partial class MainWindow : Window
{
    private const double MinRatio = 0.15;
    private const double MaxRatio = 0.85;

    private bool _layoutRestored;

    public MainWindow()
    {
        InitializeComponent();

        Loaded += OnLoaded;
        Closing += OnClosing;
        Closed += OnClosed;
    }

    private MainViewModel? ViewModel => DataContext as MainViewModel;

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_layoutRestored)
        {
            return;
        }

        _layoutRestored = true;

        var viewModel = ViewModel;

        if (viewModel is null)
        {
            return;
        }

        var settings = viewModel.Settings;

        RestoreWindow(settings);
        ApplyColumnLayout(settings);
        ApplyRatio(LeftTopRow, LeftBottomRow, settings.LeftTopRatio);
        ApplyRatio(RightTopRow, RightBottomRow, settings.RightTopRatio);

        if (settings.WindowMaximized)
        {
            WindowState = WindowState.Maximized;
        }
    }

    private void OnClosing(object? sender, CancelEventArgs e)
    {
        var viewModel = ViewModel;

        if (viewModel is null)
        {
            return;
        }

        PersistLayout(viewModel.Settings);
        viewModel.PersistSettings();
    }

    /// <summary>
    /// While a video is in playback mode the arrow keys control it instead of moving the browser
    /// selection: left and right jump backwards and forwards, up and down change the volume. The
    /// square brackets switch the playback speed.
    /// </summary>
    private void Window_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        var viewModel = ViewModel;

        if (viewModel is null || !viewModel.Preview.ShowVideoView)
        {
            return;
        }

        if (Keyboard.Modifiers != ModifierKeys.None
            || Keyboard.FocusedElement is not DependencyObject focused
            || FindAncestor<Slider>(focused) is not null
            || FindAncestor<ComboBox>(focused) is not null
            || FindAncestor<TextBox>(focused) is not null)
        {
            // Sliders, combo boxes and text boxes keep the arrow keys for themselves. The player's
            // own progress and volume sliders set Focusable="False" so that they never end up here.
            return;
        }

        var inBrowser = FindAncestor<BrowseView>(focused) is not null;
        var inPreview = FindAncestor<PreviewView>(focused) is not null;

        if (!inBrowser && !inPreview)
        {
            return;
        }

        switch (e.Key)
        {
            case Key.Left:
                viewModel.Preview.SeekBy(-PreviewViewModel.SeekStepSeconds);
                break;
            case Key.Right:
                viewModel.Preview.SeekBy(PreviewViewModel.SeekStepSeconds);
                break;
            case Key.Up:
                viewModel.Preview.VolumeUp();
                break;
            case Key.Down:
                viewModel.Preview.VolumeDown();
                break;
            case Key.OemOpenBrackets:
                viewModel.Preview.SpeedDown();
                break;
            case Key.OemCloseBrackets:
                viewModel.Preview.SpeedUp();
                break;
            default:
                return;
        }

        e.Handled = true;
    }

    private static T? FindAncestor<T>(DependencyObject element) where T : DependencyObject
    {
        for (var current = element; current is not null; current = GetParent(current))
        {
            if (current is T ancestor)
            {
                return ancestor;
            }
        }

        return null;
    }

    private static DependencyObject? GetParent(DependencyObject element) =>
        element is Visual
            ? VisualTreeHelper.GetParent(element)
            : LogicalTreeHelper.GetParent(element);

    private void OnClosed(object? sender, EventArgs e) =>
        ViewModel?.Shutdown();

    private void RestoreWindow(AppSettings settings)
    {
        // The work area of the primary monitor keeps the window on a single screen;
        // the virtual screen only decides whether a saved position is still usable.
        var workArea = SystemParameters.WorkArea;

        var width = Math.Clamp(
            settings.WindowWidth,
            MinWidth,
            Math.Max(MinWidth, workArea.Width));
        var height = Math.Clamp(
            settings.WindowHeight,
            MinHeight,
            Math.Max(MinHeight, workArea.Height));

        Width = width;
        Height = height;

        if (settings.WindowLeft is { } left
            && settings.WindowTop is { } top
            && IsVisibleOnScreen(left, top, width, height))
        {
            WindowStartupLocation = WindowStartupLocation.Manual;
            Left = left;
            Top = top;
            return;
        }

        WindowStartupLocation = WindowStartupLocation.Manual;
        Left = workArea.Left + ((workArea.Width - width) / 2);
        Top = workArea.Top + ((workArea.Height - height) / 2);
    }

    private void PersistLayout(AppSettings settings)
    {
        var bounds = WindowState == WindowState.Normal
            ? new Rect(Left, Top, ActualWidth, ActualHeight)
            : RestoreBounds;

        settings.WindowWidth = bounds.Width > 0 ? bounds.Width : settings.WindowWidth;
        settings.WindowHeight = bounds.Height > 0 ? bounds.Height : settings.WindowHeight;
        settings.WindowLeft = bounds.Width > 0 ? bounds.Left : settings.WindowLeft;
        settings.WindowTop = bounds.Height > 0 ? bounds.Top : settings.WindowTop;
        settings.WindowMaximized = WindowState == WindowState.Maximized;

        PersistColumnLayout(settings);

        settings.LeftTopRatio = GetRatio(LeftTopRow, LeftBottomRow, settings.LeftTopRatio);
        settings.RightTopRatio = GetRatio(RightTopRow, RightBottomRow, settings.RightTopRatio);
    }

    /// <summary>
    /// Stores the horizontal split as shares of the width the three columns divide. The star
    /// weights are used rather than the rendered widths: in a window too narrow for the minimum
    /// widths the grid shrinks the columns without touching their weights, and remembering the
    /// rendered widths would save that distorted layout instead of the split the user picked.
    /// </summary>
    private void PersistColumnLayout(AppSettings settings)
    {
        var total = LeftColumn.Width.Value + MiddleColumn.Width.Value + RightColumn.Width.Value;

        if (total <= 0)
        {
            return;
        }

        settings.LeftColumnRatio = LeftColumn.Width.Value / total;
        settings.RightColumnRatio = RightColumn.Width.Value / total;
    }

    private void ApplyColumnLayout(AppSettings settings)
    {
        var (left, right) = ColumnRatios.Normalize(settings.LeftColumnRatio, settings.RightColumnRatio);

        LeftColumn.Width = new GridLength(left, GridUnitType.Star);
        MiddleColumn.Width = new GridLength(1 - left - right, GridUnitType.Star);
        RightColumn.Width = new GridLength(right, GridUnitType.Star);
    }

    private static void ApplyRatio(
        RowDefinition topRow,
        RowDefinition bottomRow,
        double ratio)
    {
        var value = double.IsFinite(ratio) ? Math.Clamp(ratio, MinRatio, MaxRatio) : 0.6;

        topRow.Height = new GridLength(value, GridUnitType.Star);
        bottomRow.Height = new GridLength(1 - value, GridUnitType.Star);
    }

    private static double GetRatio(
        RowDefinition topRow,
        RowDefinition bottomRow,
        double fallback)
    {
        // The star weight is the share the splitter produced, whether the rows are still sized by
        // the splitter or were scaled down to their MinHeight by a short window.
        var total = topRow.Height.Value + bottomRow.Height.Value;

        return total <= 0
            ? fallback
            : Math.Clamp(topRow.Height.Value / total, MinRatio, MaxRatio);
    }

    private static bool IsVisibleOnScreen(double left, double top, double width, double height)
    {
        var right = left + width;
        var bottom = top + height;
        var virtualLeft = SystemParameters.VirtualScreenLeft;
        var virtualTop = SystemParameters.VirtualScreenTop;
        var virtualRight = virtualLeft + SystemParameters.VirtualScreenWidth;
        var virtualBottom = virtualTop + SystemParameters.VirtualScreenHeight;

        return right > virtualLeft
            && left < virtualRight
            && bottom > virtualTop
            && top < virtualBottom;
    }
}
