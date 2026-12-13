using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>One choice of the tolerance selector: an allowed length difference and its label.</summary>
/// <param name="ToleranceMs">Largest difference between the shortest and longest member of a group.</param>
/// <param name="Label">Text shown in the selector.</param>
public sealed record DuplicateToleranceOption(long ToleranceMs, string Label);

/// <summary>
/// Rules of the duration based duplicate search. They are pure so that the grouping can be tested
/// without a library, and so that the dialog can re-group the candidates it already has when the
/// tolerance changes, without reading any file again.
/// </summary>
public static class DuplicateScanRules
{
    /// <summary>The tolerances offered by the dialog; the second entry is the default.</summary>
    public static IReadOnlyList<DuplicateToleranceOption> ToleranceOptions { get; } =
    [
        new(0, "严格（完全相同）"),
        new(500, "±0.5 秒"),
        new(1000, "±1 秒（推荐）"),
        new(3000, "±3 秒"),
        new(10000, "±10 秒")
    ];

    /// <summary>The option the dialog starts with.</summary>
    public static DuplicateToleranceOption DefaultTolerance =>
        ToleranceOptions.First(option => option.ToleranceMs == DuplicateScanOptions.DefaultToleranceMs);

    /// <summary>
    /// Largest tolerance the dialog offers. A video whose length is that far from every other video
    /// can never end up in a group, so its picture never has to be compared.
    /// </summary>
    public static long MaxToleranceMs => ToleranceOptions.Max(option => option.ToleranceMs);

    /// <summary>Returns the option that matches a tolerance, or the closest one below it.</summary>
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
    /// Groups the candidates by length. A group starts at its shortest member and only takes videos
    /// that are within <paramref name="toleranceMs"/> of that anchor, so a long run of videos whose
    /// lengths each differ by less than the tolerance is not chained into one huge group. Candidates
    /// without a usable duration never join a group. Groups need at least two members; each group is
    /// ordered by length and carries the suggested item to keep.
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
    /// The member of a group the dialog proposes to keep: the largest file, because a re-encoded copy
    /// is usually smaller than the original. Equal sizes prefer the library copy over the external
    /// reference, then the one imported first, so the choice is stable.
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
    /// Returns the videos that share their length with at least one other video within
    /// <paramref name="maxToleranceMs"/>, i.e. the only ones that can ever be part of a group. Only
    /// those need a thumbnail fingerprint; a folder whose videos all have different lengths therefore
    /// costs no thumbnail at all, and the ones that are hashed are still valid for every tolerance the
    /// dialog offers.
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

        // The entries are compared by reference: they come from one result object, and a caller may
        // build them before the database ids are assigned.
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
    /// Groups the candidates by length and, when the pictures were compared, splits every length
    /// group into the pictures that actually match each other. Two different clips that happen to
    /// have the same length therefore end up in two groups instead of one, and a video whose picture
    /// matches nothing is listed on its own (<see cref="DuplicateGroupVisualKind.SinglePicture"/>)
    /// instead of disappearing.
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
    /// Splits one length group into picture clusters. The first member of a cluster is its anchor and
    /// only a video whose fingerprint is similar to that anchor joins it, so a chain of "each looks a
    /// bit like the next one" does not merge different scenes into one cluster. Members without a
    /// fingerprint cannot be compared and are listed alone. A length group in which nothing could be
    /// hashed is returned unchanged, so turning the picture comparison on never hides duration
    /// duplicates when no thumbnail is available at all.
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

        // Pairs (the actual copies) come first, the unmatched single pictures after them.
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
    /// Builds the candidates of a result and re-groups them with another tolerance, without touching
    /// the disk. Used when the user changes the tolerance of an open dialog.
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
