using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>容差选择框中的一个选项：允许的时长差与其显示文字。</summary>
/// <param name="ToleranceMs">分组内最短与最长成员之间允许的最大差值。</param>
/// <param name="Label">显示在选择框中的文字。</param>
public sealed record DuplicateToleranceOption(long ToleranceMs, string Label);

/// <summary>
/// 按时长查重的规则。这里是纯逻辑，因此分组逻辑无需资源库即可测试，弹窗在容差变化时也能对已有的
/// 候选重新分组，不必再次读取任何文件。
/// </summary>
public static class DuplicateScanRules
{
    /// <summary>弹窗提供的容差选项；第二项为默认值。</summary>
    public static IReadOnlyList<DuplicateToleranceOption> ToleranceOptions { get; } =
    [
        new(0, "严格（完全相同）"),
        new(500, "±0.5 秒"),
        new(1000, "±1 秒（推荐）"),
        new(3000, "±3 秒"),
        new(10000, "±10 秒")
    ];

    /// <summary>弹窗初始使用的选项。</summary>
    public static DuplicateToleranceOption DefaultTolerance =>
        ToleranceOptions.First(option => option.ToleranceMs == DuplicateScanOptions.DefaultToleranceMs);

    /// <summary>
    /// 弹窗提供的最大容差。若某个视频的时长与其他所有视频的差都超过该值，它永远进不了任何分组，
    /// 因此其画面也无需比对。
    /// </summary>
    public static long MaxToleranceMs => ToleranceOptions.Max(option => option.ToleranceMs);

    /// <summary>返回与给定容差匹配的选项；没有完全匹配时返回不超过它的最大选项。</summary>
    public static DuplicateToleranceOption ResolveTolerance(long toleranceMs)
    {
        var match = ToleranceOptions.FirstOrDefault(option => option.ToleranceMs == toleranceMs);

        if (match is not null)
        {
            return match;
        }

        return ToleranceOptions
            .Where(option => option.ToleranceMs <= toleranceMs)
            .DefaultIfEmpty(ToleranceOptions[0])
            .MaxBy(option => option.ToleranceMs)!;
    }

    /// <summary>
    /// 按时长给候选分组。分组从最短的成员开始，只纳入与该基准相差不超过
    /// <paramref name="toleranceMs"/> 的视频，因此一串相邻时长差值都小于容差的视频不会连锁成一个
    /// 大分组。没有可用时长的候选不会进入任何分组。分组至少需要两个成员；每个分组按时长排序，并带有
    /// 建议保留的项。
    /// </summary>
    public static IReadOnlyList<DuplicateGroup> GroupByDuration(
        IEnumerable<DuplicateCandidate> candidates,
        long toleranceMs)
    {
        ArgumentNullException.ThrowIfNull(candidates);

        var tolerance = Math.Max(0, toleranceMs);
        var all = candidates.ToList();

        foreach (var candidate in all)
        {
            candidate.IsSuggestedKeep = false;
        }

        var ordered = all
            .Where(candidate => candidate.DurationMs > 0)
            .OrderBy(candidate => candidate.DurationMs)
            .ThenBy(candidate => candidate.Record.FileName, StringComparer.OrdinalIgnoreCase)
            .ThenBy(candidate => candidate.Record.Id)
            .ToList();

        var groups = new List<DuplicateGroup>();
        var members = new List<DuplicateCandidate>();
        var anchorMs = 0L;

        foreach (var candidate in ordered)
        {
            if (members.Count == 0)
            {
                members.Add(candidate);
                anchorMs = candidate.DurationMs;
                continue;
            }

            if (candidate.DurationMs - anchorMs <= tolerance)
            {
                members.Add(candidate);
                continue;
            }

            Flush();
            members.Add(candidate);
            anchorMs = candidate.DurationMs;
        }

        Flush();
        return groups;

        void Flush()
        {
            if (members.Count < 2)
            {
                members.Clear();
                return;
            }

            var keep = PickSuggestedKeep(members);
            keep.IsSuggestedKeep = true;
            groups.Add(new DuplicateGroup { Items = [.. members] });
            members.Clear();
        }
    }

    /// <summary>
    /// 弹窗建议保留的组内成员：文件最大的那个，因为重新编码过的副本通常比原始文件小。大小相同时优先
    /// 资源库内的副本而非外部引用，其次优先更早导入的那个，以保证选择稳定。
    /// </summary>
    public static DuplicateCandidate PickSuggestedKeep(IReadOnlyList<DuplicateCandidate> group)
    {
        ArgumentNullException.ThrowIfNull(group);

        if (group.Count == 0)
        {
            throw new ArgumentException("组里没有视频。", nameof(group));
        }

        return group
            .OrderByDescending(candidate => candidate.Record.SizeBytes)
            .ThenBy(candidate => candidate.Record.LocationKind == MediaLocationKind.Referenced ? 1 : 0)
            .ThenBy(candidate => candidate.Record.ImportedAt)
            .ThenBy(candidate => candidate.Record.Id)
            .First();
    }

    /// <summary>
    /// 返回那些与至少一个其他视频的时长差在 <paramref name="maxToleranceMs"/> 之内的视频，也就是唯一
    /// 可能进入分组的视频。只有它们需要缩略图指纹；因此若一个文件夹里所有视频时长都不同，就不会产生
    /// 任何缩略图开销，而被计算过指纹的视频对弹窗提供的每种容差都依然有效。
    /// </summary>
    public static IReadOnlyList<VideoDurationEntry> PicturesThatCouldBeCompared(
        IReadOnlyList<VideoDurationEntry> entries,
        long maxToleranceMs)
    {
        ArgumentNullException.ThrowIfNull(entries);

        var ordered = entries
            .Where(entry => entry.DurationMs > 0)
            .OrderBy(entry => entry.DurationMs)
            .ThenBy(entry => entry.Record.Id)
            .ToList();

        // 这些条目按引用比较：它们来自同一个结果对象，调用方可能在数据库 id 分配之前就构建好了它们。
        var needed = new HashSet<VideoDurationEntry>(ReferenceEqualityComparer.Instance);

        for (var index = 0; index < ordered.Count; index++)
        {
            for (var next = index + 1; next < ordered.Count; next++)
            {
                if (ordered[next].DurationMs - ordered[index].DurationMs > maxToleranceMs)
                {
                    break;
                }

                needed.Add(ordered[index]);
                needed.Add(ordered[next]);
            }
        }

        return entries.Where(needed.Contains).ToList();
    }

    /// <summary>
    /// 先按时长给候选分组，若比对过画面，再把每个时长分组按画面真正相互匹配的情况拆分。这样两个恰好
    /// 时长相同但内容不同的片段会分成两个分组而不是一个，画面与任何其他视频都对不上的视频也会单独列出
    /// （<see cref="DuplicateGroupVisualKind.SinglePicture"/>），而不会消失。
    /// </summary>
    public static IReadOnlyList<DuplicateGroup> Group(
        IEnumerable<DuplicateCandidate> candidates,
        long toleranceMs,
        bool comparePictures)
    {
        var durationGroups = GroupByDuration(candidates, toleranceMs);

        if (!comparePictures)
        {
            return durationGroups;
        }

        var groups = new List<DuplicateGroup>();

        foreach (var group in durationGroups)
        {
            groups.AddRange(SplitByPicture(group));
        }

        return groups;
    }

    /// <summary>
    /// 把一个时长分组拆成若干画面簇。每个簇的第一个成员是它的基准，只有指纹与该基准相似的视频才会
    /// 加入，因此「每个都跟下一个有点像」这种链式关系不会把不同场景并进同一个簇。没有指纹的成员无法
    /// 比对，会单独列出。若某个时长分组里没有任何成员能算出指纹，则原样返回该分组，这样在完全没有
    /// 缩略图可用时，打开画面比对也不会隐藏按时长判定的重复。
    /// </summary>
    public static IReadOnlyList<DuplicateGroup> SplitByPicture(DuplicateGroup group)
    {
        ArgumentNullException.ThrowIfNull(group);

        if (group.Items.Count < 2 || group.Items.All(item => item.VisualHash is null))
        {
            return [group];
        }

        foreach (var item in group.Items)
        {
            item.IsSuggestedKeep = false;
        }

        var clusters = new List<List<DuplicateCandidate>>();
        var unknown = new List<DuplicateCandidate>();

        foreach (var item in group.Items)
        {
            if (item.VisualHash is not { } hash)
            {
                unknown.Add(item);
                continue;
            }

            var cluster = clusters.FirstOrDefault(candidate =>
                ThumbnailFingerprint.IsSimilar(candidate[0].VisualHash!.Value, hash));

            if (cluster is null)
            {
                clusters.Add([item]);
            }
            else
            {
                cluster.Add(item);
            }
        }

        var groups = new List<DuplicateGroup>();

        // 成对的分组（真正的副本）排在前面，未能匹配的单张画面排在后面。
        foreach (var cluster in clusters.OrderByDescending(cluster => cluster.Count))
        {
            if (cluster.Count >= 2)
            {
                PickSuggestedKeep(cluster).IsSuggestedKeep = true;

                groups.Add(new DuplicateGroup
                {
                    Items = cluster,
                    VisualKind = DuplicateGroupVisualKind.SamePicture
                });
            }
            else
            {
                groups.Add(new DuplicateGroup
                {
                    Items = cluster,
                    VisualKind = DuplicateGroupVisualKind.SinglePicture
                });
            }
        }

        foreach (var item in unknown)
        {
            groups.Add(new DuplicateGroup
            {
                Items = [item],
                VisualKind = DuplicateGroupVisualKind.SinglePicture
            });
        }

        return groups;
    }

    /// <summary>
    /// 基于一次查重结果构建候选，并用另一个容差重新分组，不访问磁盘。用于用户更改已打开弹窗的
    /// 容差时。
    /// </summary>
    public static IReadOnlyList<DuplicateGroup> Regroup(
        IEnumerable<VideoDurationEntry> entries,
        long toleranceMs,
        bool comparePictures,
        out IReadOnlyList<DuplicateCandidate> candidates)
    {
        ArgumentNullException.ThrowIfNull(entries);

        var built = entries
            .Where(entry => entry.DurationMs > 0)
            .Select(entry => new DuplicateCandidate
            {
                Record = entry.Record,
                DurationMs = entry.DurationMs,
                Width = entry.Width,
                Height = entry.Height,
                VisualHash = entry.VisualHash
            })
            .ToList();

        candidates = built;
        return Group(built, toleranceMs, comparePictures);
    }
}
