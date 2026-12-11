using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Windows;
using System.Windows.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using LibVLCSharp.Shared;
using SkiaSharp;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The right-top panel: shows the selected image, plays its frames when the image is animated, or
/// plays the selected video. The public surface below is the contract with <see cref="MainViewModel"/>
/// and the views and must not change.
/// </summary>
public sealed partial class PreviewViewModel : ObservableObject, IDisposable
{
    private const double MaxZoom = 8;
    private const int MaxDecodePixels = 4096;
    private const int MinDecodePixels = 512;
    private const int DefaultVolume = 80;

    /// <summary>Shortest delay the animation timer schedules; frames shorter than this are shown at once.</summary>
    private static readonly TimeSpan MinAnimationDelay = TimeSpan.FromMilliseconds(10);

    /// <summary>Longest delay the animation timer schedules; longer frame delays keep the last frame.</summary>
    private static readonly TimeSpan MaxAnimationDelay = TimeSpan.FromSeconds(1);

    /// <summary>How many seconds the left and right arrow keys move the playback position.</summary>
    public const int SeekStepSeconds = 5;

    /// <summary>How much one press of the up and down arrow keys changes the volume.</summary>
    public const int VolumeStep = 5;

    private readonly DispatcherTimer _playbackTimer;
    private readonly DispatcherTimer _animationTimer;
    private readonly Stopwatch _animationClock = new();
    private readonly IThumbnailService _thumbnailService;

    private Library? _library;
    private MediaRecord? _record;
    private CancellationTokenSource? _loadCancellation;

    private SKBitmap? _image;
    private bool _imageIsThumbnail;
    private AnimatedImage? _animation;
    private int _animationFrame;
    private LibVLC? _libVlc;
    private MediaPlayer? _player;
    private Media? _media;

    private double _viewportWidth;
    private double _viewportHeight;
    private bool _pauseWhenStarted;
    private bool _startupMuted;
    private bool _disposed;

    /// <summary>Creates the preview panel using the services from the composition root.</summary>
    public PreviewViewModel(AppServices services)
        : this(services?.ThumbnailService ?? throw new ArgumentNullException(nameof(services)))
    {
    }

    /// <summary>Creates the preview panel with an explicit thumbnail source. Intended for tests.</summary>
    internal PreviewViewModel(IThumbnailService thumbnailService)
    {
        ArgumentNullException.ThrowIfNull(thumbnailService);

        _thumbnailService = thumbnailService;

        _playbackTimer = new DispatcherTimer(DispatcherPriority.Render)
        {
            Interval = TimeSpan.FromMilliseconds(250)
        };

        _playbackTimer.Tick += OnPlaybackTick;

        _animationTimer = new DispatcherTimer(DispatcherPriority.Render)
        {
            Interval = TimeSpan.FromMilliseconds(AnimatedImage.ShortFrameMilliseconds)
        };

        _animationTimer.Tick += OnAnimationTick;
    }

    /// <summary>Raised when the image or its transform changed and the surface has to repaint.</summary>
    public event Action? ImageChanged;

    /// <summary>Raised when the media player was created and has to be attached to the video view.</summary>
    public event Action? PlayerChanged;

    /// <summary>File name of the shown media, or a hint when nothing is selected.</summary>
    public string Title => _record?.FileName ?? "未选择媒体";

    public bool HasMedia => _record is not null;

    public bool IsImage => _record?.Kind == MediaKind.Image;

    public bool IsVideo => _record?.Kind == MediaKind.Video;

    /// <summary>True while the image surface is shown: an image, or the thumbnail of a video.</summary>
    public bool ShowImage => IsImage || (IsVideo && !ShowVideo);

    /// <summary>True while the video view is shown, that is once playback was started.</summary>
    public bool ShowVideoView => IsVideo && ShowVideo;

    /// <summary>True while nothing is selected.</summary>
    public bool ShowHint => _record is null;

    /// <summary>True while an animated image is shown and its frames can be played.</summary>
    public bool IsAnimatedImage => _animation is not null;

    public string HintText => "在中间选择一个图片或视频以预览。";

    /// <summary>The decoded image or the current frame of an animated image, owned by this view model.</summary>
    public SKBitmap? Image => _image;

    /// <summary>Width of the image after applying its encoded orientation.</summary>
    public int DisplayWidth { get; private set; }

    /// <summary>Height of the image after applying its encoded orientation.</summary>
    public int DisplayHeight { get; private set; }

    /// <summary>Maps the encoded pixels to display coordinates centered on the origin.</summary>
    public SKMatrix Orientation { get; private set; } = SKMatrix.Identity;

    /// <summary>Zoom factor relative to "fit to panel"; 1 means fit.</summary>
    public double Zoom { get; private set; } = 1;

    /// <summary>Horizontal pan in device independent pixels.</summary>
    public double OffsetX { get; private set; }

    /// <summary>Vertical pan in device independent pixels.</summary>
    public double OffsetY { get; private set; }

    /// <summary>The media player, created when the first video is shown.</summary>
    public MediaPlayer? Player => _player;

    /// <summary>Label of the play / pause button.</summary>
    public string PlayButtonText => IsPlaying ? "暂停" : "播放";

    /// <summary>Label of the button that plays or pauses an animated image.</summary>
    public string AnimationButtonText => IsAnimationPlaying ? "暂停动图" : "播放动图";

    /// <summary>Set by the view while the user drags the seek slider.</summary>
    public bool IsSeeking { get; set; }

    [ObservableProperty]
    private bool _isLoading;

    /// <summary>Error text shown inside the panel; null when everything is fine.</summary>
    [ObservableProperty]
    private string? _message;

    [ObservableProperty]
    private bool _isPlaying;

    /// <summary>True while the frames of an animated image are being played.</summary>
    [ObservableProperty]
    private bool _isAnimationPlaying;

    [ObservableProperty]
    private bool _isMuted;

    /// <summary>Seek position in thousandths of the length.</summary>
    [ObservableProperty]
    private double _seekValue;

    [ObservableProperty]
    private int _volume = DefaultVolume;

    [ObservableProperty]
    private string _timeText = "00:00 / 00:00";

    /// <summary>
    /// For videos: false while the thumbnail is shown, true once the video view takes over
    /// (the user pressed play, or no thumbnail could be produced).
    /// </summary>
    [ObservableProperty]
    private bool _showVideo;

    /// <summary>Shows the given media item; null clears the panel.</summary>
    public void Show(Library? library, MediaRecord? record)
    {
        if (_disposed)
        {
            return;
        }

        if (ReferenceEquals(record, _record) && ReferenceEquals(library, _library))
        {
            return;
        }

        _library = library;
        _record = record;

        OnPropertyChanged(nameof(Title));
        OnPropertyChanged(nameof(HasMedia));
        OnPropertyChanged(nameof(IsImage));
        OnPropertyChanged(nameof(IsVideo));
        OnPropertyChanged(nameof(ShowHint));
        OnPropertyChanged(nameof(ShowImage));
        OnPropertyChanged(nameof(ShowVideoView));

        CancelLoad();
        StopPlayback();
        StopAnimation();
        ClearImage();
        ShowVideo = false;
        Message = null;

        if (library is null || record is null)
        {
            return;
        }

        var path = record.ResolvePath(library.RootPath);

        if (!File.Exists(path))
        {
            Message = "文件不存在。";
            return;
        }

        if (record.Kind == MediaKind.Image)
        {
            _ = LoadImageAsync(path);
        }
        else
        {
            // The player is prepared silently so that the length is known; the panel shows the
            // thumbnail until the user starts playback.
            StartPlayback(path);
            _ = LoadThumbnailAsync(library, record);
        }
    }

    /// <summary>Stops playback and clears the panel when the library closes.</summary>
    public void Stop() => Show(null, null);

    /// <summary>Reports the size of the image surface so that fit, zoom and pan can be computed.</summary>
    public void SetViewportSize(double width, double height)
    {
        if (width <= 0 || height <= 0)
        {
            return;
        }

        _viewportWidth = width;
        _viewportHeight = height;
        ClampOffsets();
    }

    /// <summary>Multiplies the zoom factor; values are clamped between fit and 8× fit.</summary>
    public void ZoomBy(double factor)
    {
        if (_image is null || _imageIsThumbnail || factor <= 0)
        {
            return;
        }

        Zoom = Math.Clamp(Zoom * factor, 1, MaxZoom);
        ClampOffsets();
    }

    /// <summary>Moves the image by the given amount of device independent pixels.</summary>
    public void PanBy(double deltaX, double deltaY)
    {
        if (_image is null || _imageIsThumbnail)
        {
            return;
        }

        OffsetX += deltaX;
        OffsetY += deltaY;
        ClampOffsets();
    }

    /// <summary>Switches between "fit to panel" and the original pixel size.</summary>
    public void ToggleFit()
    {
        if (_image is null || _imageIsThumbnail)
        {
            return;
        }

        if (Zoom > 1)
        {
            Zoom = 1;
            OffsetX = 0;
            OffsetY = 0;
        }
        else
        {
            var fit = GetFitScale();

            if (fit > 0)
            {
                Zoom = Math.Clamp(1 / fit, 1, MaxZoom);
            }
        }

        ClampOffsets();
    }

    /// <summary>Seeks to the given fraction of the length (0 to 1).</summary>
    public void SeekTo(double fraction)
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return;
        }

        try
        {
            player.Position = (float)Math.Clamp(fraction, 0, 1);
        }
        catch (Exception)
        {
            // Seeking can fail while the player is still opening the media.
        }
    }

    /// <summary>Moves the playback position by the given number of seconds, clamped to the media length.</summary>
    public void SeekBy(double seconds)
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return;
        }

        try
        {
            var length = player.Length;

            if (length <= 0)
            {
                return;
            }

            var target = GetSeekTarget(player.Time, length, seconds);
            player.Time = target;

            // Publish the new position immediately; the playback timer only refreshes it every 250 ms.
            SeekValue = target / (double)length * 1000;
            TimeText = $"{FormatTime(target)} / {FormatTime(length)}";
        }
        catch (Exception)
        {
            // Seeking can fail while the player is still opening the media.
        }
    }

    /// <summary>Raises the volume by one step; a muted player is unmuted so the change is audible.</summary>
    public void VolumeUp() => AdjustVolume(VolumeStep);

    /// <summary>Lowers the volume by one step.</summary>
    public void VolumeDown() => AdjustVolume(-VolumeStep);

    /// <summary>Changes the volume by <paramref name="delta"/> and clamps it to 0-100.</summary>
    public void AdjustVolume(int delta)
    {
        Volume = (int)Math.Clamp(Volume + (long)delta, 0, 100);

        // Raising the volume is an explicit request to hear something, so it also cancels mute.
        if (delta > 0 && IsMuted)
        {
            IsMuted = false;
        }
    }

    /// <summary>
    /// Returns the position a relative jump ends at, clamped to the media; an unknown current time counts as the start.
    /// </summary>
    internal static long GetSeekTarget(long time, long length, double seconds)
    {
        var last = Math.Max(0, length - 1);
        var current = Math.Clamp(time, 0, last);
        var delta = (long)Math.Round(seconds * 1000, MidpointRounding.AwayFromZero);

        return Math.Clamp(current + delta, 0, last);
    }

    [RelayCommand]
    private void TogglePlay()
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return;
        }

        // Playback replaces the thumbnail with the video view.
        if (!ShowVideo)
        {
            ShowVideo = true;
            ClearImage();
        }

        try
        {
            if (_pauseWhenStarted)
            {
                // The user starts playback before the first frame was paused.
                _pauseWhenStarted = false;
                RestoreMute();

                if (!player.IsPlaying)
                {
                    player.Play();
                }

                IsPlaying = true;
                return;
            }

            if (player.IsPlaying)
            {
                player.Pause();
                IsPlaying = false;
                return;
            }

            if (player.State is VLCState.Ended or VLCState.Stopped)
            {
                player.Stop();
                player.Play(_media);
            }
            else
            {
                player.Play();
            }

            IsPlaying = true;
        }
        catch (Exception exception)
        {
            Message = $"无法播放：{exception.Message}";
        }
    }

    [RelayCommand]
    private void ToggleMute() => IsMuted = !IsMuted;

    /// <summary>Pauses or resumes the animation of the shown image.</summary>
    [RelayCommand]
    private void ToggleAnimation()
    {
        if (_animation is null)
        {
            return;
        }

        if (IsAnimationPlaying)
        {
            PauseAnimation();
        }
        else
        {
            PlayAnimation(restart: false);
        }
    }

    /// <inheritdoc />
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;

        CancelLoad();
        StopPlayback();
        StopAnimation();
        _playbackTimer.Tick -= OnPlaybackTick;
        _animationTimer.Tick -= OnAnimationTick;

        ClearImage();

        if (_player is not null)
        {
            _player.EncounteredError -= OnPlayerEncounteredError;
            _player.Playing -= OnPlayerPlaying;

            try
            {
                _player.Dispose();
            }
            catch (Exception)
            {
                // The player is released while the window is closing.
            }

            _player = null;
        }

        if (_libVlc is not null)
        {
            try
            {
                _libVlc.Dispose();
            }
            catch (Exception)
            {
                // The native instance is released while the window is closing.
            }

            _libVlc = null;
        }
    }

    partial void OnIsPlayingChanged(bool value) =>
        OnPropertyChanged(nameof(PlayButtonText));

    partial void OnIsAnimationPlayingChanged(bool value) =>
        OnPropertyChanged(nameof(AnimationButtonText));

    partial void OnShowVideoChanged(bool value)
    {
        OnPropertyChanged(nameof(ShowImage));
        OnPropertyChanged(nameof(ShowVideoView));
    }

    partial void OnIsMutedChanged(bool value)
    {
        if (_player is not null && !_startupMuted)
        {
            _player.Mute = value;
        }
    }

    partial void OnVolumeChanged(int value)
    {
        if (_player is not null)
        {
            _player.Volume = Math.Clamp(value, 0, 100);
        }
    }

    private async Task LoadImageAsync(string path)
    {
        var cancellation = new CancellationTokenSource();
        _loadCancellation = cancellation;
        IsLoading = true;

        try
        {
            var maxPixels = GetDecodeLimit();

            // Animated images are decoded into frames and played; the still image path below only
            // sees files that turned out to have a single frame.
            if (MediaFormats.SupportsAnimation(path))
            {
                var animation = await Task.Run(
                    () => AnimatedImageLoader.Load(path, maxPixels, cancellation.Token),
                    cancellation.Token);

                if (!IsCurrentLoad(cancellation))
                {
                    animation?.Dispose();
                    return;
                }

                if (animation is not null)
                {
                    ShowAnimation(animation);
                    return;
                }
            }

            var (bitmap, origin) = await Task.Run(
                () => SkiaImageLoader.Load(path, maxPixels),
                cancellation.Token);

            if (!IsCurrentLoad(cancellation))
            {
                bitmap?.Dispose();
                return;
            }

            if (bitmap is null)
            {
                Message = "无法解码此图片。";
                return;
            }

            _image = bitmap;
            (DisplayWidth, DisplayHeight, Orientation) = GetOrientation(bitmap.Width, bitmap.Height, origin);
            Zoom = 1;
            OffsetX = 0;
            OffsetY = 0;
            ImageChanged?.Invoke();
        }
        catch (OperationCanceledException)
        {
            // The selection changed while the image was loading.
        }
        catch (Exception)
        {
            Message = "无法解码此图片。";
        }
        finally
        {
            if (ReferenceEquals(_loadCancellation, cancellation))
            {
                _loadCancellation = null;
                IsLoading = false;
            }

            cancellation.Dispose();
        }
    }

    /// <summary>Shows the first frame of an animated image and starts playing it.</summary>
    private void ShowAnimation(AnimatedImage animation)
    {
        _animation = animation;
        _animationFrame = 0;
        _image = animation.Frames[0];
        _imageIsThumbnail = false;
        (DisplayWidth, DisplayHeight, Orientation) = GetOrientation(
            _image.Width,
            _image.Height,
            animation.Origin);
        Zoom = 1;
        OffsetX = 0;
        OffsetY = 0;

        OnPropertyChanged(nameof(IsAnimatedImage));
        ImageChanged?.Invoke();
        PlayAnimation(restart: true);
    }

    /// <summary>Starts or resumes the frame timer; a restart begins at the first frame again.</summary>
    private void PlayAnimation(bool restart)
    {
        var animation = _animation;

        if (animation is null)
        {
            return;
        }

        if (restart || animation.GetFrameIndex(_animationClock.Elapsed) < 0)
        {
            // A finished animation starts over from its first frame.
            _animationClock.Restart();
            _animationFrame = 0;
            _image = animation.Frames[0];
            ImageChanged?.Invoke();
        }
        else
        {
            _animationClock.Start();
        }

        _animationTimer.Interval = GetAnimationDelay();
        _animationTimer.Start();
        IsAnimationPlaying = true;
    }

    private void PauseAnimation()
    {
        _animationTimer.Stop();
        _animationClock.Stop();
        IsAnimationPlaying = false;
    }

    /// <summary>Stops the animation timer and releases the decoded frames.</summary>
    private void StopAnimation()
    {
        _animationTimer.Stop();
        _animationClock.Reset();
        IsAnimationPlaying = false;

        var animation = _animation;

        if (animation is null)
        {
            return;
        }

        _animation = null;
        _animationFrame = 0;
        _image = null;              // the shown frame belongs to the animation
        animation.Dispose();
        OnPropertyChanged(nameof(IsAnimatedImage));
    }

    private void OnAnimationTick(object? sender, EventArgs e)
    {
        var animation = _animation;

        if (animation is null || _disposed)
        {
            _animationTimer.Stop();
            return;
        }

        var elapsed = _animationClock.Elapsed;
        var frame = animation.GetFrameIndex(elapsed);

        if (frame < 0)
        {
            // The last frame stays visible once a finite animation has played all of its passes.
            _animationTimer.Stop();
            _animationClock.Stop();
            IsAnimationPlaying = false;
            return;
        }

        if (frame != _animationFrame)
        {
            _animationFrame = frame;
            _image = animation.Frames[frame];
            ImageChanged?.Invoke();
        }

        _animationTimer.Interval = GetAnimationDelay();
    }

    /// <summary>Time left until the shown frame ends, clamped to the timer limits.</summary>
    private TimeSpan GetAnimationDelay()
    {
        var animation = _animation;

        if (animation is null || animation.CycleDuration <= TimeSpan.Zero)
        {
            return MaxAnimationDelay;
        }

        var position = TimeSpan.FromTicks(_animationClock.Elapsed.Ticks % animation.CycleDuration.Ticks);
        var delay = animation.GetFrameStart(_animationFrame + 1) - position;

        if (delay < MinAnimationDelay)
        {
            return MinAnimationDelay;
        }

        return delay > MaxAnimationDelay ? MaxAnimationDelay : delay;
    }

    /// <summary>
    /// Loads the cached thumbnail of a video so that the panel shows a picture before playback starts.
    /// When no thumbnail can be produced, the panel falls back to the paused first frame.
    /// </summary>
    private async Task LoadThumbnailAsync(Library library, MediaRecord record)
    {
        var cancellation = new CancellationTokenSource();
        _loadCancellation = cancellation;
        IsLoading = true;

        try
        {
            var thumbnailPath = await _thumbnailService.GetThumbnailAsync(library, record, cancellation.Token);

            if (!CanShowThumbnail(cancellation))
            {
                return;
            }

            if (thumbnailPath is null)
            {
                ShowVideo = true;
                return;
            }

            var maxPixels = GetDecodeLimit();
            var (bitmap, origin) = await Task.Run(
                () => SkiaImageLoader.Load(thumbnailPath, maxPixels),
                cancellation.Token);

            if (!CanShowThumbnail(cancellation))
            {
                bitmap?.Dispose();
                return;
            }

            if (bitmap is null)
            {
                ShowVideo = true;
                return;
            }

            _image = bitmap;
            _imageIsThumbnail = true;
            (DisplayWidth, DisplayHeight, Orientation) = GetOrientation(bitmap.Width, bitmap.Height, origin);
            Zoom = 1;
            OffsetX = 0;
            OffsetY = 0;
            ImageChanged?.Invoke();
        }
        catch (OperationCanceledException)
        {
            // The selection changed while the thumbnail was loading.
        }
        catch (Exception)
        {
            if (CanShowThumbnail(cancellation))
            {
                ShowVideo = true;
            }
        }
        finally
        {
            if (ReferenceEquals(_loadCancellation, cancellation))
            {
                _loadCancellation = null;
                IsLoading = false;
            }

            cancellation.Dispose();
        }
    }

    private bool CanShowThumbnail(CancellationTokenSource cancellation) =>
        !cancellation.IsCancellationRequested
        && !_disposed
        && ReferenceEquals(cancellation, _loadCancellation)
        && !ShowVideo;

    private void StartPlayback(string path)
    {
        try
        {
            EnsurePlayer();

            _media = new Media(_libVlc!, path, FromType.FromPath);

            // Videos are never started automatically: playback begins, silently, only to decode the
            // first frame, and is paused again as soon as the player reports that it is playing.
            _pauseWhenStarted = true;
            _startupMuted = true;
            _player!.Mute = true;
            _player.Play(_media);
            _playbackTimer.Start();
            IsPlaying = false;
        }
        catch (Exception exception)
        {
            _pauseWhenStarted = false;
            RestoreMute();
            Message = $"无法播放：{exception.Message}";
        }
    }

    private void EnsurePlayer()
    {
        if (_player is not null)
        {
            return;
        }

        Core.Initialize();

        try
        {
            _libVlc = new LibVLC("--no-metadata-network-access", "--no-video-title-show");
        }
        catch (VLCException)
        {
            // An option this build does not know must never keep the player from starting.
            _libVlc = new LibVLC();
        }

        _player = new MediaPlayer(_libVlc)
        {
            Volume = Math.Clamp(Volume, 0, 100),
            Mute = IsMuted
        };

        _player.EncounteredError += OnPlayerEncounteredError;
        _player.Playing += OnPlayerPlaying;
        PlayerChanged?.Invoke();
    }

    private void StopPlayback()
    {
        _playbackTimer.Stop();
        _pauseWhenStarted = false;
        RestoreMute();

        var player = _player;

        if (player is not null)
        {
            try
            {
                if (player.IsPlaying || player.State is VLCState.Paused or VLCState.Ended)
                {
                    player.Stop();
                }
            }
            catch (Exception)
            {
                // The player is already stopped or is being released.
            }
        }

        var media = _media;
        _media = null;

        if (media is not null)
        {
            try
            {
                media.Dispose();
            }
            catch (Exception)
            {
                // The media is released after the player stopped using it.
            }
        }

        IsPlaying = false;
        SeekValue = 0;
        TimeText = "00:00 / 00:00";
    }

    private void ClearImage()
    {
        var image = _image;
        _image = null;
        _imageIsThumbnail = false;

        // While an animation is shown the bitmap belongs to it and is released with its frames.
        if (image is not null && _animation is null)
        {
            image.Dispose();
        }

        ImageChanged?.Invoke();
    }

    private bool IsCurrentLoad(CancellationTokenSource cancellation) =>
        !cancellation.IsCancellationRequested
        && !_disposed
        && ReferenceEquals(cancellation, _loadCancellation);

    private void CancelLoad()
    {
        var cancellation = _loadCancellation;
        _loadCancellation = null;

        if (cancellation is null)
        {
            return;
        }

        cancellation.Cancel();
        cancellation.Dispose();
        IsLoading = false;
    }

    private void OnPlaybackTick(object? sender, EventArgs e)
    {
        var player = _player;

        if (player is null || _disposed)
        {
            return;
        }

        try
        {
            if (_pauseWhenStarted && player.State == VLCState.Playing)
            {
                // Safety net in case the Playing event was missed.
                _pauseWhenStarted = false;
                player.Pause();
            }

            if (_startupMuted && !player.IsPlaying)
            {
                RestoreMute();
            }

            IsPlaying = player.IsPlaying && !_pauseWhenStarted;

            if (!IsSeeking)
            {
                SeekValue = Math.Clamp(player.Position, 0f, 1f) * 1000;
            }

            TimeText = $"{FormatTime(player.Time)} / {FormatTime(player.Length)}";
        }
        catch (Exception)
        {
            // The player is being released.
        }
    }

    private void OnPlayerEncounteredError(object? sender, EventArgs e) =>
        Application.Current?.Dispatcher.BeginInvoke(new Action(() =>
        {
            if (!_disposed && IsVideo)
            {
                Message = "播放出错，无法显示此视频。";
            }
        }));

    private void OnPlayerPlaying(object? sender, EventArgs e)
    {
        if (!_pauseWhenStarted)
        {
            return;
        }

        _pauseWhenStarted = false;

        try
        {
            _player?.Pause();
        }
        catch (Exception)
        {
            // The player is being released.
        }
    }

    /// <summary>Applies the user's mute setting again once the silent first frame has been paused.</summary>
    private void RestoreMute()
    {
        if (!_startupMuted)
        {
            return;
        }

        _startupMuted = false;

        if (_player is not null)
        {
            _player.Mute = IsMuted;
        }
    }

    private int GetDecodeLimit()
    {
        var longestSide = Math.Max(_viewportWidth, _viewportHeight);

        if (longestSide <= 0)
        {
            return 2048;
        }

        // Two device pixels per device independent pixel keep the picture sharp on scaled displays.
        return (int)Math.Clamp(longestSide * 4, MinDecodePixels, MaxDecodePixels);
    }

    private double GetFitScale()
    {
        if (_image is null || _viewportWidth <= 0 || _viewportHeight <= 0)
        {
            return 0;
        }

        return Math.Min(_viewportWidth / DisplayWidth, _viewportHeight / DisplayHeight);
    }

    private void ClampOffsets()
    {
        var fit = GetFitScale();

        if (fit <= 0)
        {
            OffsetX = 0;
            OffsetY = 0;
            return;
        }

        var maxX = Math.Max(0, ((DisplayWidth * fit * Zoom) - _viewportWidth) / 2);
        var maxY = Math.Max(0, ((DisplayHeight * fit * Zoom) - _viewportHeight) / 2);

        OffsetX = Math.Clamp(OffsetX, -maxX, maxX);
        OffsetY = Math.Clamp(OffsetY, -maxY, maxY);
    }

    private static (int Width, int Height, SKMatrix Matrix) GetOrientation(
        int width,
        int height,
        SKEncodedOrigin origin)
    {
        var swap = origin is SKEncodedOrigin.LeftTop
            or SKEncodedOrigin.RightTop
            or SKEncodedOrigin.RightBottom
            or SKEncodedOrigin.LeftBottom;

        var displayWidth = swap ? height : width;
        var displayHeight = swap ? width : height;

        // Maps the encoded pixels to display coordinates in the positive quadrant.
        var toDisplay = origin switch
        {
            SKEncodedOrigin.TopRight => Multiply(Translate(width, 0), Scale(-1, 1)),
            SKEncodedOrigin.BottomRight => Multiply(Translate(width, height), Scale(-1, -1)),
            SKEncodedOrigin.BottomLeft => Multiply(Translate(0, height), Scale(1, -1)),
            SKEncodedOrigin.LeftTop => Multiply(Scale(-1, 1), Rotate(90)),
            SKEncodedOrigin.RightTop => Multiply(Translate(height, 0), Rotate(90)),
            SKEncodedOrigin.RightBottom => Multiply(
                Multiply(Translate(width, height), Scale(-1, 1)),
                Rotate(270)),
            SKEncodedOrigin.LeftBottom => Multiply(Translate(0, width), Rotate(270)),
            _ => SKMatrix.Identity
        };

        // The encoded pixels are drawn at their own origin; this matrix centers the result.
        var matrix = Multiply(Translate(-displayWidth / 2f, -displayHeight / 2f), toDisplay);

        return (displayWidth, displayHeight, matrix);
    }

    private static SKMatrix Multiply(SKMatrix outer, SKMatrix inner) => SKMatrix.Concat(outer, inner);

    private static SKMatrix Translate(float x, float y) => SKMatrix.CreateTranslation(x, y);

    private static SKMatrix Scale(float x, float y) => SKMatrix.CreateScale(x, y);

    private static SKMatrix Rotate(float degrees) => SKMatrix.CreateRotationDegrees(degrees);

    private static string FormatTime(long milliseconds)
    {
        if (milliseconds < 0)
        {
            return "00:00";
        }

        var span = TimeSpan.FromMilliseconds(milliseconds);

        return span.TotalHours >= 1
            ? span.ToString(@"h\:mm\:ss", CultureInfo.InvariantCulture)
            : span.ToString(@"mm\:ss", CultureInfo.InvariantCulture);
    }
}
