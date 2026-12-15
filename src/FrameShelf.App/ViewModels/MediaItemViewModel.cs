using System.IO;
using System.Windows.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 浏览区中的一张媒体卡片。封装 <see cref="MediaRecord"/>，连同其所属资源库，
/// 以及 UI 可切换的单项状态（选中、评分、缩略图、元数据）。
/// </summary>
public partial class MediaItemViewModel : ObservableObject
{
    private readonly Library _library;

    /// <summary>为一条数据库记录创建媒体项视图模型。</summary>
    public MediaItemViewModel(
        Library library,
        MediaRecord record,
        IReadOnlyList<Tag>? tags = null)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        Record = record ?? throw new ArgumentNullException(nameof(record));
        Tags = tags ?? [];
        _rating = record.Rating;
    }

    /// <summary>底层的数据库行。</summary>
    public MediaRecord Record { get; }

    public long Id => Record.Id;

    public MediaKind Kind => Record.Kind;

    public string FileName => Record.FileName;

    public string FilePath => Record.ResolvePath(_library.RootPath);

    public string KindLabel => Kind == MediaKind.Image ? "图片" : "视频";

    public string Extension => Path.GetExtension(FileName).TrimStart('.').ToUpperInvariant();

    public string SizeText => FormatHelpers.FormatSize(Record.SizeBytes);

    public string LastWriteTimeText => FormatHelpers.FormatTimestamp(Record.LastWriteTime);

    public bool IsReferenced => Record.LocationKind == MediaLocationKind.Referenced;

    public string LocationLabel => IsReferenced ? "外部引用" : "库内";

    public bool HasThumbnail => Thumbnail is not null;

    public bool IsRated => Rating > 0;

    public string RatingStarsText => Rating > 0 ? new string('★', Rating) : string.Empty;

    /// <summary>当前附加到该媒体项上的标签。</summary>
    public IReadOnlyList<Tag> Tags { get; private set; }

    public string TagsText => Tags.Count == 0 ? string.Empty : string.Join("、", Tags.Select(tag => tag.Name));

    /// <summary>该媒体项的元数据；由详情面板按需加载。</summary>
    public MediaMetadata? Metadata { get; set; }

    [ObservableProperty]
    private int _rating;

    [ObservableProperty]
    private bool _isSelected;

    [ObservableProperty]
    private bool _isMissing;

    [ObservableProperty]
    private ImageSource? _thumbnail;

    /// <summary>替换标签列表并通知绑定。</summary>
    public void SetTags(IReadOnlyList<Tag> tags)
    {
        Tags = tags ?? [];
        OnPropertyChanged(nameof(Tags));
        OnPropertyChanged(nameof(TagsText));
    }

    /// <summary>当标签尚不存在时添加它。</summary>
    public void AddTag(Tag tag)
    {
        if (Tags.Any(existing => existing.Id == tag.Id))
        {
            return;
        }

        SetTags([.. Tags, tag]);
    }

    /// <summary>按 ID 移除标签。</summary>
    public void RemoveTag(long tagId) =>
        SetTags(Tags.Where(tag => tag.Id != tagId).ToList());

    /// <summary>当该媒体项带有指定标签时为 true。</summary>
    public bool HasTag(long tagId) => Tags.Any(tag => tag.Id == tagId);

    partial void OnRatingChanged(int value)
    {
        OnPropertyChanged(nameof(IsRated));
        OnPropertyChanged(nameof(RatingStarsText));
    }

    partial void OnThumbnailChanged(ImageSource? value) =>
        OnPropertyChanged(nameof(HasThumbnail));

    partial void OnIsMissingChanged(bool value)
    {
        // 原文件丢失后，即使缩略图在检测到丢失之前已经加载完成，也不再显示它。
        if (value)
        {
            Thumbnail = null;
        }
    }
}
