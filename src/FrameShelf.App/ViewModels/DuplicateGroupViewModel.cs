using System.Globalization;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One group of the duplicate dialog: the videos whose lengths and, when they were compared, whose
/// pictures match. A length group that holds two different clips is split into one group per picture,
/// and a video whose picture matches nothing is shown as a group of its own.
/// </summary>
public sealed partial class DuplicateGroupViewModel : ObservableObject
{
    /// <summary>
    /// Builds the rows of a group; <paramref name="toleranceMs"/> is only used in the texts and
    /// <paramref name="picturesCompared"/> tells whether the scan asked for the picture comparison.
    /// </summary>
    public DuplicateGroupViewModel(DuplicateGroup group, long toleranceMs, bool picturesCompared)
    {
        ArgumentNullException.ThrowIfNull(group);

        VisualKind = group.VisualKind;
        IsAlone = group.VisualKind == DuplicateGroupVisualKind.SinglePicture;
        IsManual = group.VisualKind == DuplicateGroupVisualKind.Manual;

        var keep = IsAlone
            ? null
            : group.Items.FirstOrDefault(item => item.IsSuggestedKeep) ?? group.Items[0];

        Items = group.Items
            .Select(candidate => new DuplicateItemViewModel(candidate, keep, IsAlone, IsManual))
            .ToList();

        var length = FormatHelpers.FormatDuration(TimeSpan.FromMilliseconds(group.AnchorMs));
        HeaderText = IsAlone
            ? $"{length} · 1 个"
            : IsManual
                ? $"{length} · 手动合并 · {Items.Count} 个"
                : $"{length}（{DescribeTolerance(toleranceMs)}）· {Items.Count} 个";

        DetailText = DescribeDetail(group, picturesCompared);
        AnchorMs = group.AnchorMs;

        // The preview of the group opens on its first row.
        Items[0].IsCurrent = true;
    }

    /// <summary>Length of the shortest member; used to order the groups.</summary>
    public long AnchorMs { get; }

    public string HeaderText { get; }

    public string DetailText { get; }

    public IReadOnlyList<DuplicateItemViewModel> Items { get; }

    /// <summary>How the pictures of the members relate; drives the texts and the default checks.</summary>
    public DuplicateGroupVisualKind VisualKind { get; }

    /// <summary>True for a video that matched no other picture and is therefore listed on its own.</summary>
    public bool IsAlone { get; }

    /// <summary>True for a group the user merged by hand; its keep can be chosen freely.</summary>
    public bool IsManual { get; }

    /// <summary>Groups are expanded when the window opens, so the thumbnails are the first thing seen.</summary>
    [ObservableProperty]
    private bool _isExpanded = true;

    private string DescribeDetail(DuplicateGroup group, bool picturesCompared)
    {
        if (VisualKind == DuplicateGroupVisualKind.Manual)
        {
            return $"手动合并 · {DescribeDelta(group.MaxDeltaMs)}";
        }

        if (VisualKind == DuplicateGroupVisualKind.SamePicture)
        {
            return $"{DescribeDelta(group.MaxDeltaMs)} · 画面一致";
        }

        if (VisualKind == DuplicateGroupVisualKind.SinglePicture)
        {
            return group.Items[0].VisualHash is null
                ? "没有可比对的缩略图"
                : "画面与同长度的视频不同 · 未找到重复";
        }

        // The length group was not split: either the picture comparison was turned off, or none of
        // its members had a thumbnail. Only the second case is worth pointing out.
        var parts = new List<string> { DescribeDelta(group.MaxDeltaMs) };

        if (picturesCompared && group.Items.All(item => item.VisualHash is null))
        {
            parts.Add("画面未知");
        }

        return string.Join(" · ", parts);
    }

    private static string DescribeDelta(long maxDeltaMs) =>
        maxDeltaMs == 0
            ? "时长完全相同"
            : string.Create(CultureInfo.InvariantCulture, $"最大差 {maxDeltaMs / 1000.0:0.0#} 秒");

    private static string DescribeTolerance(long toleranceMs) =>
        toleranceMs <= 0
            ? "完全相同"
            : string.Create(CultureInfo.InvariantCulture, $"±{toleranceMs / 1000.0:0.#} 秒");
}
