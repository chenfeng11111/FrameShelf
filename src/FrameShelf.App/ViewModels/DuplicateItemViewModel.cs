using System.Globalization;
using System.IO;
using System.Windows.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 疑似重复分组中的一个视频：即查重弹窗中的一行，包含它据以匹配的时长、文件大小、浏览区同样会显示
/// 的缩略图，以及它的画面与弹窗建议保留的那份副本的相似程度。
/// </summary>
public sealed partial class DuplicateItemViewModel : ObservableObject
{
    private readonly DuplicateCandidate _candidate;
    private readonly DuplicateCandidate? _suggestedKeep;
    private readonly bool _isAlone;
    private readonly bool _isManualGroup;

    /// <summary>
    /// 创建一个候选视频的行。<paramref name="keep"/> 是弹窗在它所属画面簇中建议保留的成员；如果该
    /// 候选与其他任何画面都对不上、需要单独列出，则为 null。<paramref name="isManualGroup"/> 表示该
    /// 分组是用户手动合并的：即使封面不同，其副本也会被勾选，因为用户已经认定它们是副本。
    /// </summary>
    public DuplicateItemViewModel(
        DuplicateCandidate candidate,
        DuplicateCandidate? keep,
        bool isAlone = false,
        bool isManualGroup = false)
    {
        _candidate = candidate ?? throw new ArgumentNullException(nameof(candidate));
        _suggestedKeep = keep;
        _isAlone = isAlone;
        _isManualGroup = isManualGroup;

        if (!isAlone && keep is not null
            && candidate.VisualHash is { } hash && keep.VisualHash is { } keepHash)
        {
            ImageSimilarityPercent = ThumbnailFingerprint.SimilarityPercent(hash, keepHash);
        }

        // 除建议保留的副本外，其余都默认勾选，除非画面明显不同：两个时长相同但内容不同的视频，正是
        // 画面比对要排除在待移除集合之外的误报。没有画面可判断时，沿用只看时长的行为。与其他画面都
        // 对不上的候选永远不勾选：没有副本需要移除。手动合并的分组是用户的决定，所以即使封面不同，
        // 其副本仍保持勾选。
        _isChecked = !isAlone
            && !candidate.IsSuggestedKeep
            && (isManualGroup || !IsVisuallyDifferent);
    }

    public MediaRecord Record => _candidate.Record;

    public long Id => Record.Id;

    public string FileName => Record.FileName;

    /// <summary>资源库内的文件夹；对于外部引用，则是其原始位置。</summary>
    public string FolderText => Record.LocationKind == MediaLocationKind.Referenced
        ? $"外部引用 · {Record.Folder}"
        : Record.Folder.Length == 0 ? "资源库根目录" : Record.Folder;

    public string SizeText => FormatHelpers.FormatSize(Record.SizeBytes);

    /// <summary>精确到 0.1 秒的时长，因为同一分组内成员的差异就有这么小。</summary>
    public string DurationText
    {
        get
        {
            var seconds = TimeSpan.FromSeconds(Math.Floor(_candidate.DurationMs / 1000.0));
            var tenths = (_candidate.DurationMs % 1000) / 100;
            return string.Create(
                CultureInfo.InvariantCulture,
                $"{FormatHelpers.FormatDuration(seconds)}.{tenths}");
        }
    }

    public string ResolutionText => FormatHelpers.FormatResolution(_candidate.Width, _candidate.Height);

    public bool IsSuggestedKeep => _candidate.IsSuggestedKeep;

    /// <summary>为 true 表示该视频的画面与其他视频都对不上，因此单独列出。</summary>
    public bool IsAlone => _isAlone;

    public string SuggestedText => IsSuggestedKeep ? "建议保留" : string.Empty;

    /// <summary>标签文字：手动合并组里是用户自己选的，所以只写「保留」。</summary>
    public string KeepBadgeText => _isManualGroup ? "保留" : "建议保留";

    /// <summary>
    /// 该缩略图与建议保留的那份副本的缩略图的相似百分比；两者中有一个没有可比对的画面时为 null。
    /// </summary>
    public int? ImageSimilarityPercent { get; }

    /// <summary>为 true 表示两张画面都已知，且是同一帧。</summary>
    public bool IsImageSimilar =>
        ImageSimilarityPercent is { } percent
        && percent >= ThumbnailFingerprint.SimilarityThresholdPercent;

    /// <summary>为 true 表示两张画面都已知，且明显不同。</summary>
    public bool IsVisuallyDifferent =>
        ImageSimilarityPercent is { } percent
        && percent < ThumbnailFingerprint.SimilarityThresholdPercent;

    /// <summary>
    /// 是否显示红色的「画面不同」标记。手动合并的分组不显示：用户合并这些视频时已经知道它们的封面
    /// 并不一致。
    /// </summary>
    public bool ShowVisuallyDifferentBadge => !_isManualGroup && IsVisuallyDifferent;

    /// <summary>副本画面的说明文字；建议保留的副本本身作为参照。</summary>
    public string ImageSimilarityText
    {
        get
        {
            if (IsAlone)
            {
                return _candidate.VisualHash is null
                    ? "画面未知 · 未找到相似画面"
                    : "画面与同长度的视频不同";
            }

            if (IsSuggestedKeep)
            {
                return string.Empty;
            }

            return ImageSimilarityPercent switch
            {
                null => "画面未知",
                var percent when percent >= ThumbnailFingerprint.SimilarityThresholdPercent =>
                    $"画面 {percent}% 相似",
                var percent => $"画面仅 {percent}% 相似"
            };
        }
    }

    /// <summary>该文件与弹窗建议保留的副本相比的大小关系。</summary>
    public string RelativeSizeText
    {
        get
        {
            if (IsAlone)
            {
                return "无重复";
            }

            if (_suggestedKeep is null)
            {
                return string.Empty;
            }

            if (IsSuggestedKeep)
            {
                return "组内最大 · 建议保留";
            }

            var difference = Record.SizeBytes - _suggestedKeep.Record.SizeBytes;

            return difference switch
            {
                0 => "与建议保留同样大",
                < 0 => $"比建议保留小 {FormatHelpers.FormatSize(-difference)}",
                _ => $"比建议保留大 {FormatHelpers.FormatSize(difference)}"
            };
        }
    }

    public string Extension => Path.GetExtension(FileName).TrimStart('.').ToUpperInvariant();

    /// <summary>浏览区的缩略图，在该行可见时按需加载。</summary>
    [ObservableProperty]
    private ImageSource? _thumbnail;

    /// <summary>该行请求过缩略图后为 true，避免滚动时重复请求。</summary>
    public bool ThumbnailRequested { get; set; }

    /// <summary>为 true 表示该项已勾选，将被移出资源库。</summary>
    [ObservableProperty]
    private bool _isChecked;

    /// <summary>为 true 表示这是预览面板当前显示的行。</summary>
    [ObservableProperty]
    private bool _isCurrent;

    /// <summary>为 true 表示该行属于用于手动合并分组的多选。</summary>
    [ObservableProperty]
    private bool _isSelected;

    partial void OnThumbnailChanged(ImageSource? value) => OnPropertyChanged(nameof(HasThumbnail));

    public bool HasThumbnail => Thumbnail is not null;
}
