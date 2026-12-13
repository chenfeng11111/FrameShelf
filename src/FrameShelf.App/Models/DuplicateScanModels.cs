namespace FrameShelf.App.Models;

/// <summary>
/// A video of the scanned folder together with the length stored in <c>media_metadata</c>.
/// </summary>
public sealed class VideoDurationEntry
{
    public required MediaRecord Record { get; init; }

    /// <summary>Length in milliseconds; 0 when the file has no stored duration.</summary>
    public long DurationMs { get; init; }

    public int? Width { get; init; }

    public int? Height { get; init; }

    /// <summary>Fingerprint of the cached thumbnail, filled in by the duplicate scan.</summary>
    public ulong? VisualHash { get; set; }
}

/// <summary>What the duplicate scan compares and how close two lengths have to be.</summary>
public sealed class DuplicateScanOptions
{
    /// <summary>Largest difference the "suspected duplicate" groups are built with, in milliseconds.</summary>
    public const long DefaultToleranceMs = 1000;

    /// <summary>Allowed difference between the shortest and the longest video of a group.</summary>
    public long ToleranceMs { get; init; } = DefaultToleranceMs;

    /// <summary>True when the videos of subfolders of the selected folder take part as well.</summary>
    public bool IncludeSubfolders { get; init; }

    /// <summary>
    /// True when the thumbnails of the candidates are compared as well. Turning it off keeps the
    /// scan to the durations and never generates a thumbnail; the rows then show "画面未知".
    /// </summary>
    public bool CompareThumbnails { get; init; } = true;
}

/// <summary>A video that took part in the comparison, with the length it was compared by.</summary>
public sealed class DuplicateCandidate
{
    public required MediaRecord Record { get; init; }

    public long DurationMs { get; init; }

    public int? Width { get; init; }

    public int? Height { get; init; }

    /// <summary>
    /// Fingerprint of the thumbnail, or null when it was not compared (option off, or the thumbnail
    /// could not be produced). Two candidates with the same hash show the same picture.
    /// </summary>
    public ulong? VisualHash { get; set; }

    /// <summary>
    /// True for the item the rules suggest keeping when a group is resolved. It is assigned while a
    /// group is built, so it is always the answer for the group the candidate ended up in.
    /// </summary>
    public bool IsSuggestedKeep { get; set; }
}

/// <summary>How the members of a group relate by their picture.</summary>
public enum DuplicateGroupVisualKind
{
    /// <summary>Pictures were not compared; the group only holds videos of a similar length.</summary>
    NotCompared,

    /// <summary>Every member shows the same picture, so they are copies of one clip.</summary>
    SamePicture,

    /// <summary>
    /// A video whose picture is unlike that of every other member of its length group (or whose
    /// picture is unknown). It is listed on its own so that nothing disappears from the result.
    /// </summary>
    SinglePicture,

    /// <summary>
    /// A group the user merged by hand, usually because the covers differ although the videos are
    /// copies. It is kept as it is when the tolerance changes and while the window is open.
    /// </summary>
    Manual
}

/// <summary>Videos whose lengths are close enough to be considered possible copies of each other.</summary>
/// <remarks>
/// <see cref="Items"/> is ordered by length, so <see cref="AnchorMs"/> is the shortest member and the
/// group was built around it: every other member is within the tolerance of that anchor, which also
/// makes <see cref="MaxDeltaMs"/> no larger than the tolerance.
/// </remarks>
public sealed class DuplicateGroup
{
    public required IReadOnlyList<DuplicateCandidate> Items { get; init; }

    /// <summary>Whether the members share a picture; decided after the thumbnails were compared.</summary>
    public DuplicateGroupVisualKind VisualKind { get; init; } = DuplicateGroupVisualKind.NotCompared;

    /// <summary>Length of the shortest member, in milliseconds.</summary>
    public long AnchorMs => Items.Count == 0 ? 0 : Items[0].DurationMs;

    /// <summary>Difference between the longest and the shortest member, in milliseconds.</summary>
    public long MaxDeltaMs => Items.Count == 0 ? 0 : Items[^1].DurationMs - Items[0].DurationMs;
}

/// <summary>Outcome of one duplicate scan: the groups it found and what it had to skip.</summary>
public sealed class DuplicateScanResult
{
    public required IReadOnlyList<DuplicateGroup> Groups { get; init; }

    /// <summary>
    /// The videos that were compared, with the durations they were compared by. Kept so that the
    /// dialog can re-group them when the tolerance changes without reading the library again.
    /// </summary>
    public IReadOnlyList<DuplicateCandidate> Candidates { get; init; } = [];

    /// <summary>Videos of the scanned scope, whatever their duration is.</summary>
    public int VideoCount { get; init; }

    /// <summary>Videos that had a usable duration and could be compared.</summary>
    public int ComparedCount { get; init; }

    /// <summary>Videos whose duration could not be read (MediaInfo returned nothing usable).</summary>
    public int UnreadableCount { get; init; }

    /// <summary>Videos whose file is gone, so there was nothing to compare.</summary>
    public int MissingCount { get; init; }

    /// <summary>Candidates whose thumbnail was hashed, so their picture could be compared.</summary>
    public int FingerprintedCount { get; init; }

    /// <summary>Candidates without a usable thumbnail; their picture stays unknown.</summary>
    public int FingerprintMissingCount { get; init; }

    /// <summary>True when thumbnails were compared at all; false when the option was turned off.</summary>
    public bool ComparedThumbnails { get; init; }

    public long ToleranceMs { get; init; }

    public bool IncludeSubfolders { get; init; }
}

/// <summary>Which part of a scan is running.</summary>
public enum DuplicateScanStage
{
    /// <summary>Durations of the videos that were never analysed are being read one by one.</summary>
    MeasuringDurations,

    /// <summary>The thumbnails of the candidates are being hashed so the pictures can be compared.</summary>
    ComparingThumbnails,

    /// <summary>The lengths are known and the groups are being built.</summary>
    Grouping
}

/// <summary>Progress of a duplicate scan.</summary>
/// <param name="Stage">The part of the scan the numbers belong to.</param>
/// <param name="Completed">Videos measured so far (including the ones that yielded nothing).</param>
/// <param name="Total">Videos that had to be measured when the measuring started.</param>
public readonly record struct DuplicateScanProgress(DuplicateScanStage Stage, int Completed, int Total);
