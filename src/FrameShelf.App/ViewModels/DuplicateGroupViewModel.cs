using System.Globalization;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One group of the duplicate dialog: the videos whose lengths are within the tolerance, with the
/// header that says how long they are and how far apart they are.
/// </summary>
public sealed partial class DuplicateGroupViewModel : ObservableObject
{
    /// <summary>Builds the rows of a group; <paramref name="toleranceMs"/> is only used in the texts.</summary>
    public DuplicateGroupViewModel(DuplicateGroup group, long toleranceMs)
    {
        ArgumentNullException.ThrowIfNull(group);

        var keep = group.Items.FirstOrDefault(item => item.IsSuggestedKeep) ?? group.Items[0];

        Items = group.Items
            .Select(candidate => new DuplicateItemViewModel(candidate, keep))
            .ToList();

        var length = FormatHelpers.FormatDuration(TimeSpan.FromMilliseconds(group.AnchorMs));
        HeaderText = $"{length}（{DescribeTolerance(toleranceMs)}）· {Items.Count} 个";

        var knownPictures = Items.Count(item => item.ImageSimilarityPercent is not null);
        var differentPictures = Items.Count(item => item.IsVisuallyDifferent);

        var parts = new List<string>
        {
            group.MaxDeltaMs == 0
                ? "时长完全相同"
                : string.Create(
                    CultureInfo.InvariantCulture,
                    $"最大差 {group.MaxDeltaMs / 1000.0:0.0#} 秒")
        };

        if (differentPictures > 0)
        {
            parts.Add($"{differentPictures} 个画面不同");
        }
        else if (knownPictures == Items.Count)
        {
            parts.Add("画面一致");
        }
        else if (knownPictures > 0)
        {
            parts.Add("画面部分未知");
        }

        DetailText = string.Join(" · ", parts);
        AnchorMs = group.AnchorMs;

        // Every row shows its checkbox, so the preview of the group opens on its first row.
        Items[0].IsCurrent = true;
    }

    /// <summary>Length of the shortest member; used to order the groups.</summary>
    public long AnchorMs { get; }

    public string HeaderText { get; }

    public string DetailText { get; }

    public IReadOnlyList<DuplicateItemViewModel> Items { get; }

    /// <summary>Groups are expanded when the window opens, so the thumbnails are the first thing seen.</summary>
    [ObservableProperty]
    private bool _isExpanded = true;

    private static string DescribeTolerance(long toleranceMs) =>
        toleranceMs <= 0
            ? "完全相同"
            : string.Create(CultureInfo.InvariantCulture, $"±{toleranceMs / 1000.0:0.#} 秒");
}
