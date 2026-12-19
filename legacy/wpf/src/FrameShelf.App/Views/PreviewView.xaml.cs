using System.Collections.Specialized;
using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Shapes;
using System.Windows.Threading;
using FrameShelf.App.ViewModels;
using SkiaSharp;
using SkiaSharp.Views.Desktop;
using SkiaSharp.Views.WPF;

namespace FrameShelf.App.Views;

public partial class PreviewView : UserControl
{
    private const double MarkerDotSize = 9;

    private static readonly SKColor TileColor = new(0x23, 0x28, 0x38);
    private static readonly Brush MarkerDotFill = CreateFrozenBrush(0xE8, 0xB3, 0x4B);
    private static readonly Brush MarkerDotStroke = CreateFrozenBrush(0x23, 0x28, 0x38);

    private readonly List<MediaMarkerViewModel> _trackedMarkers = [];

    private PreviewViewModel? _viewModel;
    private bool _isPanning;
    private Point _panStart;

    public PreviewView()
    {
        InitializeComponent();
        DataContextChanged += OnDataContextChanged;
    }

    private void OnDataContextChanged(object sender, DependencyPropertyChangedEventArgs e)
    {
        if (_viewModel is not null)
        {
            _viewModel.ImageChanged -= OnImageChanged;
            _viewModel.PlayerChanged -= OnPlayerChanged;
            _viewModel.Markers.CollectionChanged -= OnMarkersChanged;
        }

        foreach (var marker in _trackedMarkers)
        {
            marker.PropertyChanged -= OnMarkerPropertyChanged;
        }

        _trackedMarkers.Clear();

        _viewModel = DataContext as PreviewViewModel;

        if (_viewModel is not null)
        {
            _viewModel.ImageChanged += OnImageChanged;
            _viewModel.PlayerChanged += OnPlayerChanged;
            _viewModel.Markers.CollectionChanged += OnMarkersChanged;
        }

        VideoView.MediaPlayer = _viewModel?.Player;
        RebuildMarkerLayer();
    }

    private void OnImageChanged() => ImageSurface.InvalidateVisual();

    private void OnPlayerChanged() => VideoView.MediaPlayer = _viewModel?.Player;

    private void OnMarkersChanged(object? sender, NotifyCollectionChangedEventArgs e) => RebuildMarkerLayer();

    private void OnMarkerPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is nameof(MediaMarkerViewModel.Fraction) or nameof(MediaMarkerViewModel.ToolTip))
        {
            RebuildMarkerLayer();
        }
    }

    /// <summary>在进度条上方为每个进度标记绘制一个圆点。</summary>
    private void RebuildMarkerLayer()
    {
        MarkerLayer.Children.Clear();

        foreach (var marker in _trackedMarkers)
        {
            marker.PropertyChanged -= OnMarkerPropertyChanged;
        }

        _trackedMarkers.Clear();

        var viewModel = _viewModel;

        if (viewModel is null || !viewModel.ShowMarkers || viewModel.Markers.Count == 0)
        {
            return;
        }

        foreach (var marker in viewModel.Markers)
        {
            marker.PropertyChanged += OnMarkerPropertyChanged;
            _trackedMarkers.Add(marker);
        }

        if (MarkerLayer.ActualWidth <= 0)
        {
            // 该层只有在面板完成布局后才会被测量；届时 SizeChanged 会重建它。
            return;
        }

        var (start, width) = GetTrackRange();

        if (width <= 0)
        {
            return;
        }

        foreach (var marker in viewModel.Markers)
        {
            var dot = new Ellipse
            {
                Width = MarkerDotSize,
                Height = MarkerDotSize,
                Fill = MarkerDotFill,
                Stroke = MarkerDotStroke,
                StrokeThickness = 1,
                Cursor = Cursors.Hand,
                ToolTip = marker.ToolTip,
                Tag = marker
            };

            dot.MouseLeftButtonDown += OnMarkerDotMouseLeftButtonDown;
            Canvas.SetLeft(dot, Math.Round(start + (marker.Fraction * width) - (MarkerDotSize / 2)));
            Canvas.SetTop(dot, Math.Round((MarkerLayer.ActualHeight - MarkerDotSize) / 2));
            MarkerLayer.Children.Add(dot);
        }
    }

    /// <summary>返回进度条两端圆心之间的水平范围。</summary>
    private (double Start, double Width) GetTrackRange()
    {
        SeekSlider.ApplyTemplate();

        if (SeekSlider.Template?.FindName("PART_Track", SeekSlider) is not Track track
            || track.ActualWidth <= 0)
        {
            return (MarkerDotSize / 2, Math.Max(0, MarkerLayer.ActualWidth - MarkerDotSize));
        }

        var thumbWidth = track.Thumb?.ActualWidth > 0 ? track.Thumb.ActualWidth : 14;
        var start = thumbWidth / 2;

        try
        {
            start = track.TranslatePoint(new Point(thumbWidth / 2, 0), MarkerLayer).X;
        }
        catch (InvalidOperationException)
        {
            // 模板尚未进入可视化树；此时轨道从滑块左边缘开始。
        }

        return (start, Math.Max(0, track.ActualWidth - thumbWidth));
    }

    private void OnMarkerDotMouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (sender is FrameworkElement { Tag: MediaMarkerViewModel marker })
        {
            _viewModel?.JumpToMarkerCommand.Execute(marker);
            e.Handled = true;
        }
    }

    /// <summary>
    /// 倍速下拉框关闭后把键盘焦点交回面板。该选择器刻意不可获得焦点（否则它会拦住方向键，
    /// 使其无法拖动进度），于是 WPF 会把焦点留在已关闭的下拉项上，方向键和方括号键会一直失效，
    /// 直到用户点击别处。恢复焦点的操作是延迟执行的，因为下拉框在关闭过程中会把焦点交给它的项；
    /// 并且只有当没有任何真实控件持有焦点时才会接管。
    /// </summary>
    private void PlaybackRateBox_DropDownClosed(object sender, EventArgs e) =>
        Dispatcher.BeginInvoke(DispatcherPriority.Input, new Action(TakeFocusAfterPlaybackRate));

    private void TakeFocusAfterPlaybackRate()
    {
        // 当没有别处认领焦点时，焦点最终会落在窗口或已关闭的下拉项上；
        // 其他任何控件都是真实的目标，必须保留自己的焦点。
        if (Keyboard.FocusedElement is UIElement current
            && current is not ComboBoxItem
            && current is not Window)
        {
            return;
        }

        Focus();
    }

    private void SeekSlider_SizeChanged(object sender, SizeChangedEventArgs e) => RebuildMarkerLayer();

    private void MarkerLayer_SizeChanged(object sender, SizeChangedEventArgs e) => RebuildMarkerLayer();

    private static Brush CreateFrozenBrush(byte red, byte green, byte blue)
    {
        var brush = new SolidColorBrush(Color.FromRgb(red, green, blue));
        brush.Freeze();
        return brush;
    }

    private void ImageSurface_PaintSurface(object? sender, SKPaintSurfaceEventArgs e)
    {
        var canvas = e.Surface.Canvas;
        canvas.Clear(TileColor);

        var viewModel = _viewModel;
        var bitmap = viewModel?.Image;

        if (viewModel is null || bitmap is null || viewModel.DisplayWidth <= 0 || viewModel.DisplayHeight <= 0)
        {
            return;
        }

        var info = e.Info;
        var fit = Math.Min(info.Width / (double)viewModel.DisplayWidth, info.Height / (double)viewModel.DisplayHeight);
        var scale = fit * viewModel.Zoom;
        var density = info.Width / Math.Max(1.0, ImageSurface.ActualWidth);

        canvas.Save();
        canvas.Translate(
            (float)(info.Width / 2.0 + (viewModel.OffsetX * density)),
            (float)(info.Height / 2.0 + (viewModel.OffsetY * density)));
        canvas.Scale((float)scale, (float)scale);
        canvas.Concat(viewModel.Orientation);
        canvas.DrawBitmap(
            bitmap,
            0,
            0,
            new SKSamplingOptions(SKFilterMode.Linear),
            null);
        canvas.Restore();
    }

    private void ImageSurface_SizeChanged(object sender, SizeChangedEventArgs e) =>
        _viewModel?.SetViewportSize(ImageSurface.ActualWidth, ImageSurface.ActualHeight);

    private void ImageSurface_MouseWheel(object sender, MouseWheelEventArgs e)
    {
        if (_viewModel?.Image is null)
        {
            return;
        }

        _viewModel.ZoomBy(e.Delta > 0 ? 1.25 : 0.8);
        ImageSurface.InvalidateVisual();
        e.Handled = true;
    }

    private void ImageSurface_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        var viewModel = _viewModel;

        if (viewModel?.Image is null)
        {
            return;
        }

        if (e.ClickCount == 2)
        {
            viewModel.ToggleFit();
            ImageSurface.InvalidateVisual();
            e.Handled = true;
            return;
        }

        _isPanning = true;
        _panStart = e.GetPosition(ImageSurface);
        ImageSurface.CaptureMouse();
        e.Handled = true;
    }

    private void ImageSurface_MouseMove(object sender, MouseEventArgs e)
    {
        var viewModel = _viewModel;

        if (!_isPanning || viewModel is null || e.LeftButton != MouseButtonState.Pressed)
        {
            return;
        }

        var position = e.GetPosition(ImageSurface);
        viewModel.PanBy(position.X - _panStart.X, position.Y - _panStart.Y);
        _panStart = position;

        ImageSurface.InvalidateVisual();
    }

    private void ImageSurface_MouseLeftButtonUp(object sender, MouseButtonEventArgs e)
    {
        if (!_isPanning)
        {
            return;
        }

        _isPanning = false;
        ImageSurface.ReleaseMouseCapture();
        e.Handled = true;
    }

    private void SeekSlider_DragStarted(object sender, DragStartedEventArgs e)
    {
        if (_viewModel is not null)
        {
            _viewModel.IsSeeking = true;
        }
    }

    private void SeekSlider_DragCompleted(object sender, DragCompletedEventArgs e) => EndSeek();

    private void SeekSlider_PreviewMouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        var viewModel = _viewModel;

        if (viewModel is null)
        {
            return;
        }

        viewModel.IsSeeking = true;

        if (SeekSlider.Template.FindName("PART_Track", SeekSlider) is not Track track
            || track.Thumb is not Thumb thumb
            || thumb.IsMouseOver)
        {
            // 没有可测量的轨道，或者按下的正是滑块本身：此时采用默认的拖动行为。
            return;
        }

        // 点击轨道上的任意位置都会跳到该位置；随后滑块会从那里继续拖动。
        var value = track.ValueFromPoint(e.GetPosition(track));

        SeekSlider.Value = value;
        viewModel.SeekTo(value / 1000.0);
        e.Handled = true;

        thumb.RaiseEvent(
            new MouseButtonEventArgs(Mouse.PrimaryDevice, e.Timestamp, MouseButton.Left)
            {
                RoutedEvent = UIElement.MouseLeftButtonDownEvent,
                Source = thumb
            });
    }

    private void SeekSlider_PreviewMouseLeftButtonUp(object sender, MouseButtonEventArgs e) => EndSeek();

    private void EndSeek()
    {
        var viewModel = _viewModel;

        if (viewModel is null)
        {
            return;
        }

        viewModel.IsSeeking = false;
        viewModel.SeekTo(SeekSlider.Value / 1000.0);
    }
}
