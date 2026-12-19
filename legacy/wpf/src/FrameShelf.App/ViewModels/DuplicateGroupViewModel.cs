using System.Globalization;
using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 查重弹窗中的一个分组：组内视频的时长相同，并且在比对过画面时画面也一致。若一个时长分组里包含
/// 两个不同的片段，会按画面拆分成多个分组；画面与其他任何视频都对不上的视频，则单独成为一个分组。
/// </summary>
public sealed partial class DuplicateGroupViewModel : ObservableObject
{
    /// <summary>
    /// 构建一个分组的行；<paramref name="toleranceMs"/> 只用于显示文案，
    /// <paramref name="picturesCompared"/> 表示查重时是否要求比对画面。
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

        // 分组预览默认打开第一行。
        Items[0].IsCurrent = true;
    }

    /// <summary>最短成员的时长；用于排列分组顺序。</summary>
    public long AnchorMs { get; }

    public string HeaderText { get; }

    public string DetailText { get; }

    public IReadOnlyList<DuplicateItemViewModel> Items { get; }

    /// <summary>各成员画面之间的关系；决定显示的文案和默认勾选状态。</summary>
    public DuplicateGroupVisualKind VisualKind { get; }

    /// <summary>为 true 表示该视频的画面与其他视频都对不上，因此单独列出。</summary>
    public bool IsAlone { get; }

    /// <summary>为 true 表示这是用户手动合并的分组；其保留项可以自由指定。</summary>
    public bool IsManual { get; }

    /// <summary>窗口打开时分组默认展开，这样一进来就能看到缩略图。</summary>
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

        // 该时长分组没有被拆分：要么画面比对已关闭，要么组内成员都没有缩略图。
        // 只有第二种情况值得提示。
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
