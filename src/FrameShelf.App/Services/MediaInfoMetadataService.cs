using System.IO;
using FrameShelf.App.Models;
using MediaInfo.Analysis;
using MediaInfo.Analysis.Decorators;
using MediaInfo.Analysis.Results;
using MediaInfo.Model;
using SkiaSharp;

namespace FrameShelf.App.Services;

/// <summary>
/// 使用 MediaInfo 读取媒体文件的技术元数据。分析在后台线程上运行，且从不抛出异常：
/// 无法读取的文件就没有元数据。图片尺寸回退到 SkiaSharp，它只读取编码头，
/// 不解码像素。
/// </summary>
public sealed class MediaInfoMetadataService : IMetadataService
{
    /// <summary>高于该值的帧率不合常理，会被丢弃。</summary>
    private const double MaxFrameRate = 1000;

    /// <inheritdoc />
    public async Task<MediaMetadata?> ExtractAsync(
        string filePath,
        MediaKind kind,
        CancellationToken cancellationToken = default)
    {
        if (string.IsNullOrWhiteSpace(filePath))
        {
            return null;
        }

        try
        {
            cancellationToken.ThrowIfCancellationRequested();

            return await Task.Run(() => AnalyzeAsync(filePath, kind, cancellationToken))
                .ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            // 无法分析的文件就没有元数据；这不算错误。
            return null;
        }
    }

    private static async Task<MediaMetadata?> AnalyzeAsync(
        string filePath,
        MediaKind kind,
        CancellationToken cancellationToken)
    {
        var result = await ReadWithMediaInfoAsync(filePath, cancellationToken).ConfigureAwait(false);

        return Build(filePath, kind, result);
    }

    private static async Task<MediaAnalysisResult> ReadWithMediaInfoAsync(
        string filePath,
        CancellationToken cancellationToken)
    {
        cancellationToken.ThrowIfCancellationRequested();

        // 包装器在每次调用时创建并释放，因此不会残留任何状态。
        using var analyzer = new ValidatingAnalyzer(MediaInfoAnalyzer.CreateDefault());
        var result = await analyzer.AnalyzeAsync(filePath, cancellationToken).ConfigureAwait(false);

        // 该原生库在打开文件期间无法被中断，因此调用返回后会
        // 再次检查取消标记。
        cancellationToken.ThrowIfCancellationRequested();

        return result;
    }

    private static MediaMetadata? Build(
        string filePath,
        MediaKind kind,
        MediaAnalysisResult result)
    {
        var general = result.General;
        var video = result.VideoStreams is { Count: > 0 } videoStreams ? videoStreams[0] : null;
        var audio = result.AudioStreams is { Count: > 0 } audioStreams ? audioStreams[0] : null;

        int? width = video is null ? null : Positive(video.Width);
        int? height = video is null ? null : Positive(video.Height);
        TimeSpan? duration = general is not null && general.Duration > TimeSpan.Zero
            ? general.Duration
            : null;

        if (kind == MediaKind.Image && (width is null || height is null))
        {
            var picture = ReadImageSize(filePath);

            if (picture is { } size)
            {
                width ??= size.Width;
                height ??= size.Height;
            }
        }

        var videoCodec = Clean(video?.Format);
        var audioCodec = Clean(audio?.Format);
        var bitrate = ComputeBitrate(general, filePath, duration);
        var frameRate = ComputeFrameRate(video);

        if (width is null && height is null && duration is null && videoCodec is null
            && audioCodec is null && bitrate is null && frameRate is null)
        {
            return null;
        }

        return new MediaMetadata
        {
            Width = width,
            Height = height,
            Duration = duration,
            VideoCodec = videoCodec,
            AudioCodec = audioCodec,
            Bitrate = bitrate,
            FrameRate = frameRate,
            ExtractedAt = DateTimeOffset.UtcNow
        };
    }

    /// <summary>
    /// 返回以比特每秒为单位的总比特率，
    /// MediaInfo 根据文件大小及其时长推算出该值。
    /// </summary>
    private static long? ComputeBitrate(
        GeneralMediaInfo? general,
        string filePath,
        TimeSpan? duration)
    {
        if (duration is not { } value || value <= TimeSpan.Zero)
        {
            return null;
        }

        var size = general is not null && general.Size > 0 ? general.Size : FileSize(filePath);

        if (size <= 0)
        {
            return null;
        }

        var bitsPerSecond = size * 8d / value.TotalSeconds;

        if (double.IsNaN(bitsPerSecond) || double.IsInfinity(bitsPerSecond) || bitsPerSecond < 0)
        {
            return null;
        }

        return (long)Math.Round(bitsPerSecond);
    }

    /// <summary>
    /// 返回视频流的帧率，优先采用 MediaInfo
    /// 报告的精确分数，而非取整后的数值。
    /// </summary>
    private static double? ComputeFrameRate(VideoStream? video)
    {
        if (video is null)
        {
            return null;
        }

        var frameRate = video.FrameRateNumerator > 0 && video.FrameRateDenominator > 0
            ? (double)video.FrameRateNumerator / video.FrameRateDenominator
            : video.FrameRate;

        if (double.IsNaN(frameRate) || double.IsInfinity(frameRate)
            || frameRate <= 0 || frameRate > MaxFrameRate)
        {
            return null;
        }

        return frameRate;
    }

    /// <summary>从编码头读取图片尺寸，不解码像素。</summary>
    private static (int Width, int Height)? ReadImageSize(string filePath)
    {
        try
        {
            using var codec = SKCodec.Create(filePath);

            if (codec is null)
            {
                return null;
            }

            var width = codec.Info.Width;
            var height = codec.Info.Height;

            return width > 0 && height > 0 ? (width, height) : null;
        }
        catch (Exception)
        {
            return null;
        }
    }

    private static long FileSize(string filePath)
    {
        try
        {
            var info = new FileInfo(filePath);
            return info.Exists ? info.Length : 0;
        }
        catch (Exception)
        {
            return 0;
        }
    }

    private static int? Positive(int value) => value > 0 ? value : null;

    private static string? Clean(string? value)
    {
        var trimmed = value?.Trim();
        return string.IsNullOrEmpty(trimmed) ? null : trimmed;
    }
}
