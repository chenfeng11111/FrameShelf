namespace FrameShelf.App.Models;

/// <summary>
/// Technical metadata extracted from a media file and stored in the library.
/// </summary>
public sealed class MediaMetadata
{
    public int? Width { get; init; }

    public int? Height { get; init; }

    public TimeSpan? Duration { get; init; }

    public string? VideoCodec { get; init; }

    public string? AudioCodec { get; init; }

    /// <summary>Overall bit rate in bits per second.</summary>
    public long? Bitrate { get; init; }

    /// <summary>Frames per second.</summary>
    public double? FrameRate { get; init; }

    public DateTimeOffset ExtractedAt { get; init; } = DateTimeOffset.UtcNow;
}
