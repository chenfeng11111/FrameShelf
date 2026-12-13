namespace FrameShelf.App.Models;

/// <summary>
/// 从媒体文件提取并保存在资源库中的技术元数据。
/// </summary>
public sealed class MediaMetadata
{
    public int? Width { get; init; }

    public int? Height { get; init; }

    public TimeSpan? Duration { get; init; }

    public string? VideoCodec { get; init; }

    public string? AudioCodec { get; init; }

    /// <summary>整体码率，单位为比特每秒。</summary>
    public long? Bitrate { get; init; }

    /// <summary>帧率，即每秒帧数。</summary>
    public double? FrameRate { get; init; }

    public DateTimeOffset ExtractedAt { get; init; } = DateTimeOffset.UtcNow;
}
