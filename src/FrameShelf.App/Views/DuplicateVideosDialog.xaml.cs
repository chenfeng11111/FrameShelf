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
    /// <summary>已在视口下方实例化、仍在等待缩略图的行。</summary>
    private readonly List<DuplicateItemViewModel> _pendingThumbnails = [];

    private readonly Dictionary<DuplicateItemViewModel, FrameworkElement> _rows = [];

    public DuplicateVideosDialog() => InitializeComponent();

    /// <summary>
    /// 预览占弹窗宽度的比例。两列都按比例分配，因此分隔条会把产生的分割写入两者的星号权重；
    /// 窗口再次打开时，弹窗服务会把该比例恢复回来，从而让分隔条停在用户上次离开的位置，
    /// 重启之后也是如此。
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
    /// 行变为可见时请求缩略图。结果的行并未虚拟化，因此在视口下方实例化的行会生成用户根本
    /// 看不到的缩略图；这些行改为等待 <see cref="ResultScroll_ScrollChanged"/>。缩略图本身与
    /// 浏览区卡片来自同一条流水线（以及同一个缓存）。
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
    /// 为当前位于视口内的待处理行加载缩略图。各行会在 <see cref="Row_Loaded"/> 中自行登记；
    /// 在列表还没有视口高度时（首次布局）就已实例化的行，会在布局就绪后由这里统一处理。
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
        // 延迟处理：在 Loaded 时刻，滚动视图不一定已经测量好视口。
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
            // 在布局与这次检查之间，该行已离开可视化树。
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

        // 与在浏览区双击卡片相同：把文件交给默认程序打开。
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

        // 下拉框或文本框会保留自己的按键；只有结果列表会控制预览的跳转。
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
                // 获得焦点的按钮会被空格键点击，这种情况交给按钮自己处理。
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
