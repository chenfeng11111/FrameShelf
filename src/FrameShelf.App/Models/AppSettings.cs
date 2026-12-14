using System.Text.Json.Serialization;

namespace FrameShelf.App.Models;

/// <summary>
/// 应用级偏好设置，存储在资源库之外（窗口、布局、最近打开的资源库）。
/// </summary>
public sealed class AppSettings
{
    /// <summary>为单个资源库的缩略图预留的默认磁盘空间：1 GB。</summary>
    public const long DefaultThumbnailCacheLimitBytes = 1024L * 1024 * 1024;

    /// <summary>查重窗口中预览默认占用的宽度比例。</summary>
    public const double DefaultDuplicatePreviewRatio = 0.3134;

    /// <summary>查重窗口中预览可占用的最小比例。</summary>
    public const double MinDuplicatePreviewRatio = 0.15;

    /// <summary>查重窗口中预览可占用的最大比例。</summary>
    public const double MaxDuplicatePreviewRatio = 0.75;

    public double WindowWidth { get; set; } = 1320;

    public double WindowHeight { get; set; } = 840;

    public double? WindowLeft { get; set; }

    public double? WindowTop { get; set; }

    public bool WindowMaximized { get; set; }

    /// <summary>主窗口左侧栏占用的窗口宽度比例。</summary>
    public double LeftColumnRatio { get; set; } = ColumnRatios.DefaultLeft;

    /// <summary>主窗口右侧栏占用的窗口宽度比例。</summary>
    public double RightColumnRatio { get; set; } = ColumnRatios.DefaultRight;

    /// <summary>
    /// 左侧栏的像素宽度，由以像素保存水平分割的旧版本写入。加载设置时它会被转换为
    /// <see cref="LeftColumnRatio"/>，随后被清空，因此绝不会再写回。
    /// </summary>
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public double? LeftColumnWidth { get; set; }

    /// <summary>右侧栏的像素宽度；参见 <see cref="LeftColumnWidth"/>。</summary>
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public double? RightColumnWidth { get; set; }

    /// <summary>
    /// 预览占用的查重窗口宽度比例，用于还原用户拖动过的分隔条。该窗口的两栏都按比例布局，
    /// 因此在任何窗口尺寸下该比例都成立。
    /// </summary>
    public double DuplicatePreviewRatio { get; set; } = DefaultDuplicatePreviewRatio;

    /// <summary>
    /// 查重窗口上次选择的时长容差，单位为毫秒。下次打开查重窗口（包括重启应用后）沿用该值；
    /// 只保存查重选项中的值。
    /// </summary>
    public long DuplicateToleranceMs { get; set; } = DuplicateScanOptions.DefaultToleranceMs;

    /// <summary>文件夹树占用的左栏高度比例（0-1）。</summary>
    public double LeftTopRatio { get; set; } = 0.6;

    /// <summary>预览占用的右栏高度比例（0-1）。</summary>
    public double RightTopRatio { get; set; } = 0.6;

    public int ItemsPerRow { get; set; } = BrowseZoom.DefaultItemsPerRow;

    public string? FfmpegPath { get; set; }

    /// <summary>
    /// 视频预览的播放速度，以正常速度的倍数表示（参见
    /// <see cref="PlaybackRates.Supported"/>）。该值会被记住，以便下次启动时以用户选择的速度开始播放。
    /// </summary>
    public double PlaybackRate { get; set; } = PlaybackRates.Normal;

    /// <summary>
    /// 应用内唯一的评分备注。所有媒体项和所有资源库共用这份备注，悬停详情面板中的评分备注按钮时显示。
    /// </summary>
    public string RatingNote { get; set; } = string.Empty;

    /// <summary>
    /// 单个资源库内缩略图缓存可占用的最大磁盘空间，单位为字节。缓存超出该上限时，
    /// 会删除最久未使用的缩略图。
    /// </summary>
    /// <remarks>0 表示不限制；负值则回退到默认值。</remarks>
    public long ThumbnailCacheLimitBytes { get; set; } = DefaultThumbnailCacheLimitBytes;

    public List<RecentLibrary> RecentLibraries { get; set; } = [];

    /// <summary>
    /// 可调整大小的弹窗尺寸，以每个弹窗稳定的 id 为键。重启后重新打开的弹窗会沿用其关闭时的尺寸；
    /// 应用该尺寸时会限制在窗口最小尺寸和工作区范围内。
    /// </summary>
    public Dictionary<string, WindowSize> DialogSizes { get; set; } = new(StringComparer.OrdinalIgnoreCase);
}

public sealed class RecentLibrary
{
    public string Path { get; set; } = string.Empty;

    public string Name { get; set; } = string.Empty;

    public DateTimeOffset LastOpened { get; set; }
}

/// <summary>窗口的外部尺寸，单位为设备无关像素。</summary>
public sealed class WindowSize
{
    public double Width { get; set; }

    public double Height { get; set; }
}
