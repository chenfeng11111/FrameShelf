using System.Collections.ObjectModel;
using System.Diagnostics;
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
/// 右上方面板：显示选中的图片，图片为动图时播放其帧，或播放选中的视频。
/// 下面公开的成员是与 <see cref="MainViewModel"/> 及视图之间的约定，不得更改。
/// </summary>
public sealed partial class PreviewViewModel : ObservableObject, IDisposable
{
    private const double MaxZoom = 8;
    private const int MaxDecodePixels = 4096;
    private const int MinDecodePixels = 512;
    private const int DefaultVolume = 80;

    /// <summary>动画定时器调度的最短延迟；短于该时长的帧会立即显示。</summary>
    private static readonly TimeSpan MinAnimationDelay = TimeSpan.FromMilliseconds(10);

    /// <summary>动画定时器调度的最长延迟；帧延迟超过该时长时保留最后一帧。</summary>
    private static readonly TimeSpan MaxAnimationDelay = TimeSpan.FromSeconds(1);

    /// <summary>LibVLC 对本地文件的预读缓存（毫秒）；慢速移动硬盘上更大缓存可减少断流与花屏。</summary>
    internal const int FileCachingMs = 3000;

    /// <summary>左右方向键每次移动播放位置的秒数。</summary>
    public const int SeekStepSeconds = 5;

    /// <summary>每按一次上下方向键改变音量的幅度。</summary>
    public const int VolumeStep = 5;

    private readonly DispatcherTimer _playbackTimer;
    private readonly DispatcherTimer _animationTimer;
    private readonly Stopwatch _animationClock = new();
    private readonly IThumbnailService _thumbnailService;
    private readonly IDialogService? _dialogs;
    private readonly IAppSettingsService? _settings;
    private readonly MediaPlaybackCoordinator _playbackCoordinator;

    private Library? _library;
    private MediaRecord? _record;
    private ILibraryStore? _store;
    private CancellationTokenSource? _loadCancellation;
    private long _markerMediaId;
    private long _markerDurationMs;
    private int _markerVersion;
    private long _pendingSeekMs = -1;

    /// <summary>播放器最后一次被要求使用的倍速；NaN 表示下次需要重新应用。</summary>
    private double _appliedPlaybackRate = double.NaN;

    /// <summary>选择框显示的倍速；由构造函数赋值，此后不会为 null。</summary>
    private PlaybackRateOption _selectedPlaybackRate;

    private SKBitmap? _image;
    private bool _imageIsThumbnail;
    private AnimatedImage? _animation;
    private int _animationFrame;
    private LibVLC? _libVlc;
    private MediaPlayer? _player;
    private Media? _media;
    private string? _currentVideoPath;
    private bool _playbackStarted;
    private IDisposable? _playbackLease;

    private double _viewportWidth;
    private double _viewportHeight;
    private bool _disposed;

    /// <summary>使用组合根中的服务创建预览面板。</summary>
    public PreviewViewModel(AppServices services)
        : this(
            (services ?? throw new ArgumentNullException(nameof(services))).ThumbnailService,
            services.Dialogs,
            services.Settings,
            services.PlaybackCoordinator)
    {
    }

    /// <summary>使用显式依赖创建预览面板，供测试使用。</summary>
    internal PreviewViewModel(
        IThumbnailService thumbnailService,
        IDialogService? dialogs = null,
        IAppSettingsService? settings = null,
        MediaPlaybackCoordinator? playbackCoordinator = null)
    {
        ArgumentNullException.ThrowIfNull(thumbnailService);

        _thumbnailService = thumbnailService;
        _dialogs = dialogs;
        _settings = settings;
        _playbackCoordinator = playbackCoordinator ?? new MediaPlaybackCoordinator();

        // 选择框与生效的倍速是同一个选择：保存的倍速未知或缺失时，回退到最接近的
        // 可选倍速，这样播放器永远不会收到它会拒绝的倍速。
        PlaybackRateOptions =
        [
            .. PlaybackRates.Supported.Select(rate => new PlaybackRateOption(rate, PlaybackRates.Format(rate)))
        ];

        _selectedPlaybackRate = GetPlaybackRateOption(settings?.Current.PlaybackRate ?? PlaybackRates.Normal);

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

    /// <summary>图片或其变换发生变化、画布需要重绘时引发。</summary>
    public event Action? ImageChanged;

    /// <summary>媒体播放器已创建、需要挂接到视频视图时引发。</summary>
    public event Action? PlayerChanged;

    /// <summary>面板需要在状态栏显示消息时引发，例如添加进度标记之后。</summary>
    public event Action<string>? StatusRequested;

    /// <summary>当前视频的进度标记，按位置排序。</summary>
    public ObservableCollection<MediaMarkerViewModel> Markers { get; } = [];

    /// <summary>
    /// 为 false 时隐藏进度标记条并停止标记编辑；查重窗口会把它设为 false，
    /// 因为它只比较副本，从不为标记挂接存储。
    /// </summary>
    public bool MarkerEditingEnabled { get; set; } = true;

    /// <summary>选中视频时为 true；进度标记条仅对视频显示。</summary>
    public bool ShowMarkers => MarkerEditingEnabled && IsVideo;

    /// <summary>当前视频至少有一个进度标记时为 true。</summary>
    public bool HasMarkers => Markers.Count > 0;

    /// <summary>可以添加标记时为 true，即视频播放器已准备好。</summary>
    public bool CanAddMarker => IsVideo && _media is not null;

    /// <summary>当前视频还没有任何进度标记时显示的提示。</summary>
    public string MarkerHintText =>
        "播放或点击进度条定位到需要的位置，再点「＋ 添加标记」记录当前进度并填写备注；点击标记即可跳转。";

    /// <summary>连接已打开资源库的存储，以便读取和写入标记及元数据时长。</summary>
    public void AttachStore(ILibraryStore? store)
    {
        _store = store;

        if (store is not null && _record is { Kind: MediaKind.Video } record)
        {
            _ = LoadMetadataDurationAsync(record.Id);
        }
    }

    /// <summary>当前媒体的文件名；未选择任何内容时显示提示文案。</summary>
    public string Title => _record?.FileName ?? "未选择媒体";

    public bool HasMedia => _record is not null;

    public bool IsImage => _record?.Kind == MediaKind.Image;

    public bool IsVideo => _record?.Kind == MediaKind.Video;

    /// <summary>显示图片画布时为 true：图片本身，或视频的缩略图。</summary>
    public bool ShowImage => IsImage || (IsVideo && !ShowVideo);

    /// <summary>显示视频视图时为 true，即播放已经开始之后。</summary>
    public bool ShowVideoView => IsVideo && ShowVideo;

    /// <summary>未选择任何内容时为 true。</summary>
    public bool ShowHint => _record is null;

    /// <summary>正在显示动图且可以播放其帧时为 true。</summary>
    public bool IsAnimatedImage => _animation is not null;

    public string HintText => "在中间选择一个图片或视频以预览。";

    /// <summary>解码后的图片或动图的当前帧，由该视图模型负责释放。</summary>
    public SKBitmap? Image => _image;

    /// <summary>应用自身记录的图像方向之后，图片的宽度。</summary>
    public int DisplayWidth { get; private set; }

    /// <summary>应用自身记录的图像方向之后，图片的高度。</summary>
    public int DisplayHeight { get; private set; }

    /// <summary>把编码像素映射到以原点为中心的显示坐标。</summary>
    public SKMatrix Orientation { get; private set; } = SKMatrix.Identity;

    /// <summary>相对于「适应面板」的缩放倍数；1 表示适应。</summary>
    public double Zoom { get; private set; } = 1;

    /// <summary>水平平移量，单位为设备无关像素。</summary>
    public double OffsetX { get; private set; }

    /// <summary>垂直平移量，单位为设备无关像素。</summary>
    public double OffsetY { get; private set; }

    /// <summary>媒体播放器，在显示第一个视频时创建。</summary>
    public MediaPlayer? Player => _player;

    /// <summary>播放 / 暂停按钮的文案。</summary>
    public string PlayButtonText => IsPlaying ? "暂停" : "播放";

    /// <summary>播放或暂停动图的按钮文案。</summary>
    public string AnimationButtonText => IsAnimationPlaying ? "暂停动图" : "播放动图";

    /// <summary>用户拖动进度滑杆期间由视图置位。</summary>
    public bool IsSeeking { get; set; }

    [ObservableProperty]
    private bool _isLoading;

    /// <summary>面板内显示的错误文本；一切正常时为 null。</summary>
    [ObservableProperty]
    private string? _message;

    [ObservableProperty]
    private bool _isPlaying;

    /// <summary>正在播放动图的帧时为 true。</summary>
    [ObservableProperty]
    private bool _isAnimationPlaying;

    [ObservableProperty]
    private bool _isMuted;

    /// <summary>跳转位置，按总时长的千分比表示。</summary>
    [ObservableProperty]
    private double _seekValue;

    [ObservableProperty]
    private int _volume = DefaultVolume;

    [ObservableProperty]
    private string _timeText = "00:00 / 00:00";

    /// <summary>
    /// 对视频而言：显示缩略图时为 false，视频视图接管后为 true
    /// （用户按下播放，或无法生成缩略图）。
    /// </summary>
    [ObservableProperty]
    private bool _showVideo;

    /// <summary>显示指定的媒体项；传 null 清空面板。</summary>
    public void Show(Library? library, MediaRecord? record)
    {
        if (_disposed)
        {
            return;
        }

        if (IsSameMedia(library, record, _library, _record))
        {
            // 重新加载浏览区时会为已经显示的媒体传入新的记录对象。
            // 为此重启预览会在每次筛选或排序变化时中断播放。
            _record = record;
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
        OnPropertyChanged(nameof(ShowMarkers));

        CancelLoad();
        ResetPlayback();
        StopAnimation();
        ClearImage();
        ShowVideo = false;
        Message = null;
        _pendingSeekMs = -1;
        ResetMarkers();
        OnPropertyChanged(nameof(CanAddMarker));

        if (library is null || record is null)
        {
            return;
        }

        if (record.Kind == MediaKind.Video && MarkerEditingEnabled)
        {
            // 标记属于资源库数据，因此即使文件本身缺失也会照常列出。
            _markerMediaId = record.Id;
            _ = LoadMarkersAsync(record.Id);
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
            // 选中视频只显示封面并从元数据读取时长；直到用户真正点击播放才创建媒体并播放。
            _currentVideoPath = path;
            _ = LoadMetadataDurationAsync(record.Id);
            _ = LoadThumbnailAsync(library, record);
        }

        OnPropertyChanged(nameof(CanAddMarker));
    }

    /// <summary>
    /// 更新当前视频的时长；供详情面板在从文件提取并保存元数据后通知预览面板。
    /// </summary>
    internal void UpdateDurationFromMetadata(long mediaId, MediaMetadata? metadata)
    {
        if (_disposed || _record is not { Kind: MediaKind.Video } record || record.Id != mediaId)
        {
            return;
        }

        if (metadata?.Duration is not { } duration || duration <= TimeSpan.Zero)
        {
            return;
        }

        ApplyDuration((long)Math.Round(duration.TotalMilliseconds, MidpointRounding.AwayFromZero));
    }

    /// <summary>从资源库数据库读取当前视频的元数据时长，避免为了获知时长而启动播放器。</summary>
    private async Task LoadMetadataDurationAsync(long mediaId)
    {
        var store = _store;

        if (store is null)
        {
            return;
        }

        try
        {
            var metadata = await store.GetMetadataAsync(mediaId);

            if (_disposed || _record is not { Kind: MediaKind.Video } record || record.Id != mediaId)
            {
                return;
            }

            if (metadata?.Duration is { } duration && duration > TimeSpan.Zero)
            {
                ApplyDuration((long)Math.Round(duration.TotalMilliseconds, MidpointRounding.AwayFromZero));
            }
        }
        catch (Exception)
        {
            // 时长只是显示信息；读取失败时等待播放后由播放器提供。
        }
    }

    private void ApplyDuration(long durationMs)
    {
        if (durationMs <= 0)
        {
            return;
        }

        UpdateMarkerDuration(durationMs);

        if (_player is null || !_playbackStarted)
        {
            TimeText = $"00:00 / {FormatHelpers.FormatTime(durationMs)}";
        }
    }

    /// <summary>资源库关闭时停止播放并清空面板。</summary>
    public void Stop() => Show(null, null);

    /// <summary>
    /// 当两个参数描述的是当前已显示的媒体时返回 true。每次重新加载浏览区都会重建记录，
    /// 因此已显示媒体的身份是同一资源库内的记录 id 与存储路径，而非对象本身。
    /// </summary>
    internal static bool IsSameMedia(
        Library? library,
        MediaRecord? record,
        Library? currentLibrary,
        MediaRecord? currentRecord)
    {
        if (!ReferenceEquals(library, currentLibrary))
        {
            return false;
        }

        if (record is null || currentRecord is null)
        {
            return record is null && currentRecord is null;
        }

        return currentRecord.Id == record.Id
            && string.Equals(currentRecord.StoredPath, record.StoredPath, StringComparison.Ordinal);
    }

    /// <summary>
    /// 从资源库数据库把视频的进度标记加载到 <see cref="Markers"/> 中。
    /// 对已不再显示的媒体返回的结果会被丢弃。
    /// </summary>
    internal async Task LoadMarkersAsync(long mediaId)
    {
        var store = _store;

        if (store is null)
        {
            return;
        }

        var version = _markerVersion;

        try
        {
            var markers = await store.GetMarkersAsync(mediaId);

            if (_disposed || _markerMediaId != mediaId || version != _markerVersion)
            {
                // 此时已切换到另一个媒体项，或者期间添加/删除了标记。
                return;
            }

            Markers.Clear();

            foreach (var marker in markers.OrderBy(marker => marker.PositionMs).ThenBy(marker => marker.Id))
            {
                Markers.Add(new MediaMarkerViewModel(marker, _markerDurationMs));
            }

            NotifyMarkersChanged();
        }
        catch (OperationCanceledException)
        {
            // 加载标记期间资源库被关闭了。
        }
        catch (Exception)
        {
            // 标记只是附加功能：数据库读不出来时视频仍然可以播放。
        }
    }

    /// <summary>切换到其他媒体项或没有媒体项时清空标记列表。</summary>
    private void ResetMarkers()
    {
        _markerMediaId = 0;
        _markerDurationMs = 0;
        _markerVersion++;

        if (Markers.Count == 0)
        {
            return;
        }

        Markers.Clear();
        NotifyMarkersChanged();
    }

    /// <summary>插入标记，并保持列表按位置排序。</summary>
    private void InsertMarker(MediaMarkerViewModel marker)
    {
        var index = Markers.Count;

        while (index > 0 && Markers[index - 1].PositionMs > marker.PositionMs)
        {
            index--;
        }

        Markers.Insert(index, marker);
    }

    private void NotifyMarkersChanged() =>
        OnPropertyChanged(nameof(HasMarkers));

    /// <summary>报告图片画布的尺寸，以便计算适应、缩放与平移。</summary>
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

    /// <summary>乘以缩放倍数；取值被限制在适应与 8 倍适应之间。</summary>
    public void ZoomBy(double factor)
    {
        if (_image is null || _imageIsThumbnail || factor <= 0)
        {
            return;
        }

        Zoom = Math.Clamp(Zoom * factor, 1, MaxZoom);
        ClampOffsets();
    }

    /// <summary>按给定的设备无关像素量平移图片。</summary>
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

    /// <summary>在「适应面板」与原始像素尺寸之间切换。</summary>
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

    /// <summary>跳转到总时长的指定比例位置（0 到 1）。</summary>
    public void SeekTo(double fraction)
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return;
        }

        // 显式跳转优先于尚未能应用的待处理标记跳转。
        _pendingSeekMs = -1;

        try
        {
            player.Position = (float)Math.Clamp(fraction, 0, 1);
        }
        catch (Exception)
        {
            // 播放器仍在打开媒体，此时跳转可能失败。
        }
    }

    /// <summary>按给定秒数移动播放位置，并限制在媒体时长范围内。</summary>
    public void SeekBy(double seconds)
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return;
        }

        // 显式跳转优先于尚未能应用的待处理标记跳转。
        _pendingSeekMs = -1;

        try
        {
            var length = player.Length;

            if (length <= 0)
            {
                return;
            }

            SeekToPosition(GetSeekTarget(player.Time, length, seconds));
        }
        catch (Exception)
        {
            // 播放器仍在打开媒体，此时跳转可能失败。
        }
    }

    /// <summary>
    /// 跳转到以毫秒给定的位置，并限制在媒体时长范围内。没有播放器或其时长未知时返回
    /// false，因此标记绝不会让播放器崩溃。
    /// </summary>
    public bool SeekToPosition(long positionMs)
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return false;
        }

        try
        {
            var length = player.Length;

            if (length <= 0)
            {
                return false;
            }

            var target = Math.Clamp(positionMs, 0, Math.Max(0, length - 1));
            player.Time = target;

            // 立即发布新位置；播放定时器每 250 毫秒才刷新一次。
            SeekValue = target / (double)length * 1000;
            TimeText = $"{FormatHelpers.FormatTime(target)} / {FormatHelpers.FormatTime(length)}";
            return true;
        }
        catch (Exception)
        {
            // 播放器仍在打开媒体，此时跳转可能失败。
            return false;
        }
    }

    /// <summary>播放器的当前位置（毫秒）；视频尚未准备好时为 -1。</summary>
    private long GetCurrentPositionMs()
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return -1;
        }

        try
        {
            var length = player.Length;
            var time = Math.Max(0, player.Time);

            return length > 0 ? Math.Clamp(time, 0, Math.Max(0, length - 1)) : time;
        }
        catch (Exception)
        {
            // 播放器仍在打开媒体。
            return -1;
        }
    }

    /// <summary>把音量提高一档；静音的播放器会取消静音，以便听到变化。</summary>
    public void VolumeUp() => AdjustVolume(VolumeStep);

    /// <summary>把音量降低一档。</summary>
    public void VolumeDown() => AdjustVolume(-VolumeStep);

    /// <summary>按 <paramref name="delta"/> 调整音量，并限制在 0-100。</summary>
    public void AdjustVolume(int delta)
    {
        Volume = (int)Math.Clamp(Volume + (long)delta, 0, 100);

        // 调高音量意味着明确希望听到声音，因此同时取消静音。
        if (delta > 0 && IsMuted)
        {
            IsMuted = false;
        }
    }

    /// <summary>
    /// 返回相对跳转的终点位置，并限制在媒体范围内；当前时间未知时按起点计算。
    /// </summary>
    internal static long GetSeekTarget(long time, long length, double seconds)
    {
        var last = Math.Max(0, length - 1);
        var current = Math.Clamp(time, 0, last);
        var delta = (long)Math.Round(seconds * 1000, MidpointRounding.AwayFromZero);

        return Math.Clamp(current + delta, 0, last);
    }

    /// <summary>播放速度选择框提供的倍速，从慢到快。</summary>
    public IReadOnlyList<PlaybackRateOption> PlaybackRateOptions { get; }

    /// <summary>应用于播放的倍速，即正常速度的倍数。</summary>
    public double PlaybackRate => SelectedPlaybackRate.Rate;

    /// <summary>
    /// 选择框显示并应用到播放器的倍速。取值始终是 <see cref="PlaybackRateOptions"/> 中的一项；
    /// 绑定清空时会以当前选中项作答，因此选择框永远不会变空。
    /// </summary>
    public PlaybackRateOption SelectedPlaybackRate
    {
        get => _selectedPlaybackRate;
        set
        {
            if (value is null)
            {
                // 选择框绝不能丢失选中项：把当前选中项回报给绑定。
                OnPropertyChanged();
                return;
            }

            var option = GetPlaybackRateOption(value.Rate);

            if (Equals(option, _selectedPlaybackRate))
            {
                return;
            }

            _selectedPlaybackRate = option;

            OnPropertyChanged();
            OnPropertyChanged(nameof(PlaybackRate));

            ApplyPlaybackRate();
            PersistPlaybackRate(option.Rate);

            if (IsVideo)
            {
                RequestStatus($"播放速度 {option.Label}");
            }
        }
    }

    /// <summary>切换到下一档更快的倍速；最快档保持不变。</summary>
    public void SpeedUp() => StepPlaybackRate(1);

    /// <summary>切换到下一档更慢的倍速；最慢档保持不变。</summary>
    public void SpeedDown() => StepPlaybackRate(-1);

    /// <summary>把任意倍速映射到代表它的可选项，不支持时取最接近的一项。</summary>
    private PlaybackRateOption GetPlaybackRateOption(double rate)
    {
        var normalized = PlaybackRates.Normalize(rate);

        foreach (var option in PlaybackRateOptions)
        {
            if (option.Rate == normalized)
            {
                return option;
            }
        }

        return PlaybackRateOptions.First(option => option.Rate == PlaybackRates.Normal);
    }

    /// <summary>在各档倍速之间移动选择，到首尾时保持不变。</summary>
    private void StepPlaybackRate(int delta)
    {
        var index = 0;

        for (var candidate = 0; candidate < PlaybackRateOptions.Count; candidate++)
        {
            if (ReferenceEquals(PlaybackRateOptions[candidate], _selectedPlaybackRate))
            {
                index = candidate;
                break;
            }
        }

        SelectedPlaybackRate = PlaybackRateOptions[
            Math.Clamp(index + delta, 0, PlaybackRateOptions.Count - 1)];
    }

    /// <summary>
    /// 把 <see cref="PlaybackRate"/> 推送给播放器。LibVLC 只在其输入打开后才接受倍速，
    /// 因此选中项变化、首次播放事件与播放定时器都会应用它；
    /// 当播放器仍报告倍速未变时，定时器会重试。
    /// </summary>
    private void ApplyPlaybackRate()
    {
        var player = _player;

        if (player is null || _media is null)
        {
            return;
        }

        try
        {
            if (player.SetRate((float)PlaybackRate) == 0)
            {
                _appliedPlaybackRate = PlaybackRate;
            }
        }
        catch (Exception)
        {
            // 播放器正在释放；下一个定时器周期会再次尝试。
        }
    }

    /// <summary>记住本次选择的倍速供下次使用；配置文件不可写时保留在内存中。</summary>
    private void PersistPlaybackRate(double rate)
    {
        var settings = _settings;

        if (settings is null || settings.Current.PlaybackRate == rate)
        {
            return;
        }

        settings.Current.PlaybackRate = rate;

        try
        {
            settings.Save();
        }
        catch (Exception)
        {
            // 设置无法写入时，倍速在本次会话内依然生效。
        }
    }

    [RelayCommand]
    private void TogglePlay()
    {
        if (_disposed)
        {
            return;
        }

        if (_media is null)
        {
            // 选中的视频尚未开始播放：第一次点击“播放”才创建媒体并真正播放。
            if (!IsVideo || _currentVideoPath is null)
            {
                return;
            }

            if (!ShowVideo)
            {
                ShowVideo = true;
                ClearImage();
            }

            EnsurePlaying();
            return;
        }

        var player = _player;

        if (player is null)
        {
            return;
        }

        try
        {
            if (player.IsPlaying)
            {
                // 暂停不释放播放占用：同文件的缩略图生成与元数据读取仍会延后，
                // 直到用户真正停止播放、播放结束或切换到其他视频。
                player.Pause();
                IsPlaying = false;
                return;
            }
        }
        catch (Exception exception)
        {
            Message = $"无法播放：{exception.Message}";
            return;
        }

        if (!ShowVideo)
        {
            ShowVideo = true;
            ClearImage();
        }

        EnsurePlaying();
    }

    /// <summary>
    /// 停止当前视频播放并释放播放占用，重置到起点并恢复显示封面；
    /// 之后再次点击播放会从头开始播放。
    /// </summary>
    [RelayCommand]
    private void StopPlayback()
    {
        if (_disposed)
        {
            return;
        }

        _playbackTimer.Stop();
        _pendingSeekMs = -1;

        var player = _player;

        if (player is not null)
        {
            try
            {
                if (player.IsPlaying
                    || player.State is VLCState.Opening
                        or VLCState.Buffering
                        or VLCState.Paused
                        or VLCState.Ended)
                {
                    player.Stop();
                }
            }
            catch (Exception)
            {
                // 播放器已经停止，或正在被释放。
            }
        }

        var media = _media;
        _media = null;
        _playbackStarted = false;

        if (media is not null)
        {
            try
            {
                media.Dispose();
            }
            catch (Exception)
            {
                // 播放器停止使用媒体后再释放它。
            }
        }

        ReleasePlaybackLease();
        IsPlaying = false;
        SeekValue = 0;
        _appliedPlaybackRate = double.NaN;
        TimeText = _markerDurationMs > 0
            ? $"00:00 / {FormatHelpers.FormatTime(_markerDurationMs)}"
            : "00:00 / 00:00";
        OnPropertyChanged(nameof(CanAddMarker));

        if (ShowVideo)
        {
            ShowVideo = false;
            ClearImage();

            if (_library is { } library && _record is { } record)
            {
                _ = LoadThumbnailAsync(library, record);
            }
        }
    }

    /// <summary>
    /// 在当前播放位置添加标记。备注是可选的：备注留空时只记录时间点，
    /// 取消输入框则不会添加任何内容。
    /// </summary>
    [RelayCommand]
    private async Task AddMarkerAsync()
    {
        var record = _record;
        var store = _store;
        var dialogs = _dialogs;

        if (record is null || record.Kind != MediaKind.Video)
        {
            return;
        }

        if (store is null)
        {
            RequestStatus("请先打开资源库后再添加进度标记。");
            return;
        }

        if (dialogs is null)
        {
            return;
        }

        var position = GetCurrentPositionMs();

        if (position < 0)
        {
            RequestStatus("播放器尚未准备好，暂时无法添加进度标记。");
            return;
        }

        var timeText = FormatHelpers.FormatTime(position);

        // 位置在弹窗之前就已捕获，因此正在播放的视频不会改变标记位置。
        var note = dialogs.PromptText(
            "添加进度标记",
            $"当前进度 {timeText}。可以为这个标记添加备注（留空则只记录时间点）：");

        if (note is null)
        {
            return;
        }

        await AddMarkerAtAsync(position, note);
    }

    /// <summary>为当前视频保存标记，并插入到标记列表中。</summary>
    internal async Task<MediaMarkerViewModel?> AddMarkerAtAsync(long positionMs, string? note)
    {
        var record = _record;
        var store = _store;

        if (record is null || record.Kind != MediaKind.Video || store is null)
        {
            return null;
        }

        try
        {
            var marker = await store.AddMarkerAsync(record.Id, Math.Max(0, positionMs), note);

            if (_disposed || !ReferenceEquals(_record, record))
            {
                return null;
            }

            var viewModel = new MediaMarkerViewModel(marker, _markerDurationMs);
            InsertMarker(viewModel);
            _markerVersion++;
            NotifyMarkersChanged();
            RequestStatus($"已在 {viewModel.TimeText} 添加进度标记。");
            return viewModel;
        }
        catch (Exception exception)
        {
            _dialogs?.ShowError($"添加进度标记失败：{exception.Message}", "进度标记");
            return null;
        }
    }

    /// <summary>跳转到标记：显示视频画面并从该标记继续播放。</summary>
    [RelayCommand]
    private void JumpToMarker(MediaMarkerViewModel? marker)
    {
        if (marker is null)
        {
            return;
        }

        if (_player is null || _media is null)
        {
            RequestStatus("视频尚未准备好，无法跳转。");
            return;
        }

        if (!ShowVideo)
        {
            ShowVideo = true;
            ClearImage();
        }

        // 点击标记即表示希望从该处观看，因此开始或继续播放。
        EnsurePlaying();

        // 播放器可能仍在打开媒体：此时先记下跳转，等时长可用后再应用。
        _pendingSeekMs = SeekToPosition(marker.PositionMs) ? -1 : marker.PositionMs;
    }

    /// <summary>编辑已有标记的备注。</summary>
    [RelayCommand]
    private async Task EditMarkerNoteAsync(MediaMarkerViewModel? marker)
    {
        var store = _store;
        var dialogs = _dialogs;

        if (marker is null || store is null || dialogs is null)
        {
            return;
        }

        var note = dialogs.PromptText(
            "编辑标记备注",
            $"编辑 {marker.TimeText} 的标记备注（留空则只保留时间点）：",
            marker.Note);

        if (note is null)
        {
            return;
        }

        await UpdateMarkerNoteAsync(marker, note);
    }

    /// <summary>为标记保存新的备注并刷新其条目。</summary>
    internal async Task<bool> UpdateMarkerNoteAsync(MediaMarkerViewModel marker, string? note)
    {
        var store = _store;

        if (marker is null || store is null)
        {
            return false;
        }

        var normalized = MediaMarker.NormalizeNote(note);

        try
        {
            await store.UpdateMarkerNoteAsync(marker.Id, normalized);
        }
        catch (Exception exception)
        {
            _dialogs?.ShowError($"保存标记备注失败：{exception.Message}", "进度标记");
            return false;
        }

        if (!_disposed)
        {
            marker.Note = normalized;
            RequestStatus($"已更新 {marker.TimeText} 的标记备注。");
        }

        return true;
    }

    /// <summary>从资源库数据库和标记列表中删除一个标记。</summary>
    [RelayCommand]
    private Task RemoveMarkerAsync(MediaMarkerViewModel? marker) => DeleteMarkerAsync(marker);

    /// <summary>删除单个标记；没有可删除的内容或存储失败时返回 false。</summary>
    internal async Task<bool> DeleteMarkerAsync(MediaMarkerViewModel? marker)
    {
        var store = _store;

        if (marker is null || store is null)
        {
            return false;
        }

        try
        {
            await store.RemoveMarkerAsync(marker.Id);
        }
        catch (Exception exception)
        {
            _dialogs?.ShowError($"删除进度标记失败：{exception.Message}", "进度标记");
            return false;
        }

        if (_disposed)
        {
            return true;
        }

        Markers.Remove(marker);
        _markerVersion++;
        NotifyMarkersChanged();
        RequestStatus($"已删除 {marker.TimeText} 的进度标记。");
        return true;
    }

    private void RequestStatus(string message) => StatusRequested?.Invoke(message);

    /// <summary>
    /// 直接启动或继续播放当前视频，不在播放与暂停之间切换。
    /// 首次调用时按需创建媒体；播放器拒绝该调用时返回 false。
    /// </summary>
    private bool EnsurePlaying()
    {
        if (!EnsurePlaybackMedia())
        {
            return false;
        }

        var player = _player!;
        var media = _media!;

        AcquirePlaybackLease();

        try
        {
            if (!_playbackStarted || player.State is VLCState.Ended or VLCState.Stopped or VLCState.Error)
            {
                if (player.State is VLCState.Playing or VLCState.Paused or VLCState.Ended or VLCState.Error)
                {
                    player.Stop();
                }

                player.Play(media);
                _playbackStarted = true;
            }
            else if (!player.IsPlaying)
            {
                player.Play();
            }

            IsPlaying = true;
            _playbackTimer.Start();

            // LibVLC 会拒绝在输入打开之前设置的倍速，因此在这里再次应用。
            ApplyPlaybackRate();
            return true;
        }
        catch (Exception exception)
        {
            ReleasePlaybackLease();
            Message = $"无法播放：{exception.Message}";
            return false;
        }
    }

    /// <summary>按需创建播放器与当前视频的媒体对象，但不启动播放。</summary>
    private bool EnsurePlaybackMedia()
    {
        if (_player is not null && _media is not null)
        {
            return true;
        }

        var path = _currentVideoPath;

        if (path is null)
        {
            return false;
        }

        try
        {
            EnsurePlayer();
            _media = new Media(_libVlc!, path, FromType.FromPath);
            _appliedPlaybackRate = double.NaN;
            _playbackStarted = false;
            OnPropertyChanged(nameof(CanAddMarker));
            return true;
        }
        catch (Exception exception)
        {
            var media = _media;
            _media = null;
            media?.Dispose();
            Message = $"无法播放：{exception.Message}";
            return false;
        }
    }

    [RelayCommand]
    private void ToggleMute() => IsMuted = !IsMuted;

    /// <summary>暂停或恢复当前图片的动画。</summary>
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
        ResetPlayback();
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
                // 窗口关闭时播放器被释放。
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
                // 窗口关闭时原生实例被释放。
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
        if (_player is not null)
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

            // 动图会被解码成帧再播放；下面的静态图片路径只会
            // 处理最终被判定为单帧的文件。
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
            // 图片加载期间选中项发生了变化。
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

    /// <summary>显示动图的第一帧并开始播放。</summary>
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

    /// <summary>启动或继续帧定时器；重启时从第一帧重新开始。</summary>
    private void PlayAnimation(bool restart)
    {
        var animation = _animation;

        if (animation is null)
        {
            return;
        }

        if (restart || animation.GetFrameIndex(_animationClock.Elapsed) < 0)
        {
            // 播放完毕的动画从第一帧重新开始。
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

    /// <summary>停止动画定时器并释放解码后的帧。</summary>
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
        _image = null;              // 显示的帧属于该动画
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
            // 有限动画播放完所有轮次后，最后一帧保持可见。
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

    /// <summary>当前帧结束前剩余的时间，并限制在定时器的上下限内。</summary>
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
    /// 加载视频的缓存缩略图作为封面；选中视频只显示封面，直到用户真正点击播放。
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
                // 没有封面时保持封面区域，直到用户真正点击播放再显示视频视图。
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
            // 缩略图加载期间选中项发生了变化。
        }
        catch (Exception)
        {
            // 无法生成封面时保持封面区域，直到用户点击播放。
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

    private void EnsurePlayer()
    {
        if (_player is not null)
        {
            return;
        }

        Core.Initialize();

        try
        {
            _libVlc = new LibVLC(
                "--no-metadata-network-access",
                "--no-video-title-show",
                $"--file-caching={FileCachingMs}");
        }
        catch (VLCException)
        {
            // 本次构建不认识的选项绝不能阻止播放器启动。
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

    private void ResetPlayback()
    {
        _playbackTimer.Stop();
        _pendingSeekMs = -1;

        var player = _player;

        if (player is not null)
        {
            try
            {
                if (player.IsPlaying
                    || player.State is VLCState.Opening
                        or VLCState.Buffering
                        or VLCState.Paused
                        or VLCState.Ended)
                {
                    player.Stop();
                }
            }
            catch (Exception)
            {
                // 播放器已经停止，或正在被释放。
            }
        }

        var media = _media;
        _media = null;
        _playbackStarted = false;
        _currentVideoPath = null;

        if (media is not null)
        {
            try
            {
                media.Dispose();
            }
            catch (Exception)
            {
                // 播放器停止使用媒体后再释放它。
            }
        }

        ReleasePlaybackLease();
        IsPlaying = false;
        SeekValue = 0;
        TimeText = "00:00 / 00:00";
        _appliedPlaybackRate = double.NaN;
    }

    private void AcquirePlaybackLease()
    {
        if (_playbackLease is not null)
        {
            return;
        }

        var path = _currentVideoPath;

        if (path is not null)
        {
            _playbackLease = _playbackCoordinator.BeginPlayback(path);
        }
    }

    private void ReleasePlaybackLease()
    {
        var lease = _playbackLease;
        _playbackLease = null;
        lease?.Dispose();
    }

    private void ClearImage()
    {
        var image = _image;
        _image = null;
        _imageIsThumbnail = false;

        // 显示动画期间，位图属于该动画，并随其帧一起释放。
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
            if (player.State is VLCState.Ended or VLCState.Error)
            {
                ReleasePlaybackLease();
            }

            IsPlaying = player.IsPlaying;

            if (IsPlaying && _appliedPlaybackRate != PlaybackRate)
            {
                // 播放器可能在其输入打开之前拒绝了该倍速。
                ApplyPlaybackRate();
            }

            if (!IsSeeking)
            {
                SeekValue = Math.Clamp(player.Position, 0f, 1f) * 1000;
            }

            var length = player.Length;
            UpdateMarkerDuration(length);

            if (_pendingSeekMs >= 0 && SeekToPosition(_pendingSeekMs))
            {
                _pendingSeekMs = -1;
            }

            var total = length > 0 ? length : _markerDurationMs;
            TimeText = $"{FormatHelpers.FormatTime(player.Time)} / {FormatHelpers.FormatTime(total)}";
        }
        catch (Exception)
        {
            // 播放器正在被释放。
        }
    }

    /// <summary>
    /// 在播放器获知媒体时长后，把标记圆点放到进度条上；
    /// 视频仍在打开时无法获得时长。
    /// </summary>
    private void UpdateMarkerDuration(long length)
    {
        if (length <= 0 || length == _markerDurationMs)
        {
            return;
        }

        _markerDurationMs = length;

        foreach (var marker in Markers)
        {
            marker.UpdateDuration(length);
        }
    }

    private void OnPlayerEncounteredError(object? sender, EventArgs e) =>
        Application.Current?.Dispatcher.BeginInvoke(new Action(() =>
        {
            if (!_disposed && IsVideo)
            {
                ReleasePlaybackLease();
                IsPlaying = false;
                Message = "播放出错，无法显示此视频。";
            }
        }));

    private void OnPlayerPlaying(object? sender, EventArgs e)
    {
        // 输入此时已打开，因此这是应用倍速的最早时机。
        ApplyPlaybackRate();
    }

    private int GetDecodeLimit()
    {
        var longestSide = Math.Max(_viewportWidth, _viewportHeight);

        if (longestSide <= 0)
        {
            return 2048;
        }

        // 每个设备无关像素对应两个设备像素，以便在缩放显示时保持画面清晰。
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

        // 把编码像素映射到正象限内的显示坐标。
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

        // 编码像素以自身原点绘制；此矩阵用于把结果居中。
        var matrix = Multiply(Translate(-displayWidth / 2f, -displayHeight / 2f), toDisplay);

        return (displayWidth, displayHeight, matrix);
    }

    private static SKMatrix Multiply(SKMatrix outer, SKMatrix inner) => SKMatrix.Concat(outer, inner);

    private static SKMatrix Translate(float x, float y) => SKMatrix.CreateTranslation(x, y);

    private static SKMatrix Scale(float x, float y) => SKMatrix.CreateScale(x, y);

    private static SKMatrix Rotate(float degrees) => SKMatrix.CreateRotationDegrees(degrees);
}
