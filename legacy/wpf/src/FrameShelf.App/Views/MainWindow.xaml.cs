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
    /// 视频处于播放模式时，方向键用于控制播放而不再移动浏览区中的选中项：左右快退与快进，
    /// 上下调节音量。方括号键用于切换播放速度。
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
            // 滑块、下拉框和文本框会保留方向键自用。播放器自身的进度滑块和音量滑块设置了
            // Focusable="False"，因此它们永远不会走到这里。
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
        // 主显示器的工作区保证窗口落在单块屏幕内；
        // 虚拟屏幕只用于判断保存的位置是否仍然可用。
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
    /// 把水平分割保存为三列所分宽度中的占比。这里使用星号权重而不是实际渲染宽度：当窗口窄于
    /// 最小宽度之和时，网格会压缩各列却不改变权重，若记录渲染宽度，保存下来的就是这个失真的
    /// 布局，而不是用户选择的分割比例。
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
        // 星号权重就是分隔条产生的占比，无论这些行仍由分隔条决定尺寸，
        // 还是因为窗口太矮而被压缩到 MinHeight。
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
