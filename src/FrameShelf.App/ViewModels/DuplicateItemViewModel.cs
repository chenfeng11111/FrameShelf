using System.IO;
using System.Windows.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One video of a suspected duplicate group: the row of the duplicate dialog, with the length it was
/// matched by, its file size and the thumbnail the browser shows for it as well.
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

        // Everything but the suggested copy starts checked: the user usually removes the copies and
        // keeps the original, and a wrong choice is one click away either way.
        _isChecked = !candidate.IsSuggestedKeep;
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
                System.Globalization.CultureInfo.InvariantCulture,
                $"{FormatHelpers.FormatDuration(seconds)}.{tenths}");
        }
    }

    public string ResolutionText => FormatHelpers.FormatResolution(_candidate.Width, _candidate.Height);

    public bool IsSuggestedKeep => _candidate.IsSuggestedKeep;

    public string SuggestedText => IsSuggestedKeep ? "建议保留" : string.Empty;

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
