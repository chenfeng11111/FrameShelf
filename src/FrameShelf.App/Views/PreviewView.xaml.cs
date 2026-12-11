using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using FrameShelf.App.ViewModels;
using SkiaSharp;
using SkiaSharp.Views.Desktop;
using SkiaSharp.Views.WPF;

namespace FrameShelf.App.Views;

public partial class PreviewView : UserControl
{
    private static readonly SKColor TileColor = new(0x23, 0x28, 0x38);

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
        }

        _viewModel = DataContext as PreviewViewModel;

        if (_viewModel is not null)
        {
            _viewModel.ImageChanged += OnImageChanged;
            _viewModel.PlayerChanged += OnPlayerChanged;
        }

        VideoView.MediaPlayer = _viewModel?.Player;
    }

    private void OnImageChanged() => ImageSurface.InvalidateVisual();

    private void OnPlayerChanged() => VideoView.MediaPlayer = _viewModel?.Player;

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
            // No track to measure, or the thumb itself was pressed: the default drag applies.
            return;
        }

        // A click anywhere on the track jumps to that position; the thumb then keeps dragging from there.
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
