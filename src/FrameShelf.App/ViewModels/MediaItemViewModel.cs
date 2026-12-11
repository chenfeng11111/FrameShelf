using System.IO;
using System.Windows.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One media card in the browser. Wraps a <see cref="MediaRecord"/> together with its library and
/// the per-item state that the UI toggles (selection, rating, thumbnail, metadata).
/// </summary>
public partial class MediaItemViewModel : ObservableObject
{
    private readonly Library _library;

    /// <summary>Creates the item view model for a database record.</summary>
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

    /// <summary>The underlying database row.</summary>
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

    /// <summary>Tags currently attached to this item.</summary>
    public IReadOnlyList<Tag> Tags { get; private set; }

    public string TagsText => Tags.Count == 0 ? string.Empty : string.Join("、", Tags.Select(tag => tag.Name));

    /// <summary>Metadata of the item; loaded on demand by the detail panel.</summary>
    public MediaMetadata? Metadata { get; set; }

    [ObservableProperty]
    private int _rating;

    [ObservableProperty]
    private bool _isSelected;

    [ObservableProperty]
    private bool _isMissing;

    [ObservableProperty]
    private ImageSource? _thumbnail;

    /// <summary>Replaces the tag list and notifies bindings.</summary>
    public void SetTags(IReadOnlyList<Tag> tags)
    {
        Tags = tags ?? [];
        OnPropertyChanged(nameof(Tags));
        OnPropertyChanged(nameof(TagsText));
    }

    /// <summary>Adds a tag when it is not already present.</summary>
    public void AddTag(Tag tag)
    {
        if (Tags.Any(existing => existing.Id == tag.Id))
        {
            return;
        }

        SetTags([.. Tags, tag]);
    }

    /// <summary>Removes a tag by id.</summary>
    public void RemoveTag(long tagId) =>
        SetTags(Tags.Where(tag => tag.Id != tagId).ToList());

    /// <summary>True when the item carries the given tag.</summary>
    public bool HasTag(long tagId) => Tags.Any(tag => tag.Id == tagId);

    partial void OnRatingChanged(int value)
    {
        OnPropertyChanged(nameof(IsRated));
        OnPropertyChanged(nameof(RatingStarsText));
    }

    partial void OnThumbnailChanged(ImageSource? value) =>
        OnPropertyChanged(nameof(HasThumbnail));
}
