using FrameShelf.App.Models;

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
    /// Builds the candidates of a result and re-groups them with another tolerance, without touching
    /// the disk. Used when the user changes the tolerance of an open dialog.
    /// </summary>
    public static IReadOnlyList<DuplicateGroup> Regroup(
        IEnumerable<VideoDurationEntry> entries,
        long toleranceMs,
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
                Height = entry.Height
            })
            .ToList();

        candidates = built;
        return GroupByDuration(built, toleranceMs);
    }
}
