using System.Globalization;
using System.IO;
using System.Windows.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One video of a suspected duplicate group: the row of the duplicate dialog, with the length it was
/// matched by, its file size, the thumbnail the browser shows for it as well, and how much its picture
/// agrees with the copy the dialog suggests keeping.
/// </summary>
public sealed partial class DuplicateItemViewModel : ObservableObject
{
    private readonly DuplicateCandidate _candidate;
    private readonly DuplicateCandidate _suggestedKeep;

    /// <summary>Creates the row of a candidate that belongs to <paramref name="keep"/>'s group.</summary>
    public DuplicateItemViewModel(DuplicateCandidate candidate, DuplicateCandidate keep)
    {
        _candidate = candidate ?? throw new ArgumentNullException(nameof(candidate));
        _suggestedKeep = keep ?? throw new ArgumentNullException(nameof(keep));

        if (candidate.VisualHash is { } hash && keep.VisualHash is { } keepHash)
        {
            ImageSimilarityPercent = ThumbnailFingerprint.SimilarityPercent(hash, keepHash);
        }

        // Everything but the suggested copy starts checked, unless the pictures clearly differ: two
        // videos of the same length that show something else are exactly the false positive the
        // visual comparison is meant to keep out of the removal set. Without a picture to judge, the
        // duration-only behaviour is kept.
        _isChecked = !candidate.IsSuggestedKeep && !IsVisuallyDifferent;
    }

    public MediaRecord Record => _candidate.Record;

    public long Id => Record.Id;

    public string FileName => Record.FileName;

    /// <summary>Folder inside the library, or the original location of an external reference.</summary>
    public string FolderText => Record.LocationKind == MediaLocationKind.Referenced
        ? $"外部引用 · {Record.Folder}"
        : Record.Folder.Length == 0 ? "资源库根目录" : Record.Folder;

    public string SizeText => FormatHelpers.FormatSize(Record.SizeBytes);

    /// <summary>Length with a tenth of a second, because the members of a group differ that little.</summary>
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

    public string SuggestedText => IsSuggestedKeep ? "建议保留" : string.Empty;

    /// <summary>
    /// How much this thumbnail agrees with the thumbnail of the suggested copy, or null when one of
    /// the two has no picture to compare.
    /// </summary>
    public int? ImageSimilarityPercent { get; }

    /// <summary>True when both pictures are known and they show the same frame.</summary>
    public bool IsImageSimilar =>
        ImageSimilarityPercent is { } percent
        && percent >= ThumbnailFingerprint.SimilarityThresholdPercent;

    /// <summary>True when both pictures are known and they clearly differ.</summary>
    public bool IsVisuallyDifferent =>
        ImageSimilarityPercent is { } percent
        && percent < ThumbnailFingerprint.SimilarityThresholdPercent;

    /// <summary>Line shown for the picture of a copy; the suggested copy itself is the reference.</summary>
    public string ImageSimilarityText
    {
        get
        {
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

    /// <summary>How this file compares with the copy the dialog suggests keeping.</summary>
    public string RelativeSizeText
    {
        get
        {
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

    /// <summary>Thumbnail of the browser, loaded on demand when the row becomes visible.</summary>
    [ObservableProperty]
    private ImageSource? _thumbnail;

    /// <summary>True once the row asked for its thumbnail, so a scroll does not ask twice.</summary>
    public bool ThumbnailRequested { get; set; }

    /// <summary>True while this is checked for removal.</summary>
    [ObservableProperty]
    private bool _isChecked;

    /// <summary>True for the row the preview panel currently shows.</summary>
    [ObservableProperty]
    private bool _isCurrent;

    partial void OnThumbnailChanged(ImageSource? value) => OnPropertyChanged(nameof(HasThumbnail));

    public bool HasThumbnail => Thumbnail is not null;
}
