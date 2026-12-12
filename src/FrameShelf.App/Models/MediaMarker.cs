namespace FrameShelf.App.Models;

/// <summary>
/// A progress marker (bookmark) on a video: a position in milliseconds together with an optional
/// note. Markers belong to one media item and are stored in the library database.
/// </summary>
public sealed class MediaMarker
{
    /// <summary>Longest note kept for a marker; longer input is truncated when it is saved.</summary>
    public const int MaxNoteLength = 200;

    public long Id { get; init; }

    public long MediaId { get; init; }

    /// <summary>Position in milliseconds from the start of the video; never negative.</summary>
    public long PositionMs { get; init; }

    /// <summary>Optional note shown next to the marker; empty when the marker only marks a time.</summary>
    public string Note { get; init; } = string.Empty;

    public DateTimeOffset CreatedAt { get; init; }

    /// <summary>
    /// Trims a note and limits its length so that the value stored in the database always fits the
    /// marker chip. An empty result means "no note".
    /// </summary>
    public static string NormalizeNote(string? note)
    {
        var trimmed = (note ?? string.Empty).Trim();

        return trimmed.Length <= MaxNoteLength ? trimmed : trimmed[..MaxNoteLength];
    }
}
