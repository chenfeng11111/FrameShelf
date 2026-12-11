using System.IO;
using FrameShelf.App.Models;
using MediaInfo.Analysis;
using MediaInfo.Analysis.Decorators;
using MediaInfo.Analysis.Results;
using MediaInfo.Model;
using SkiaSharp;

namespace FrameShelf.App.Services;

/// <summary>
/// Reads technical metadata from media files with MediaInfo. The analysis runs on a background
/// thread and never throws: a file that cannot be read simply has no metadata. Image dimensions
/// fall back to SkiaSharp, which reads the codec header without decoding the pixels.
/// </summary>
public sealed class MediaInfoMetadataService : IMetadataService
{
    /// <summary>Frame rates above this value are not plausible and are discarded.</summary>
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
            // A file that cannot be analyzed has no metadata; that is not an error.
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

        // The wrapper is created and released for every call, so no state survives it.
        using var analyzer = new ValidatingAnalyzer(MediaInfoAnalyzer.CreateDefault());
        var result = await analyzer.AnalyzeAsync(filePath, cancellationToken).ConfigureAwait(false);

        // The native library cannot be interrupted while it opens the file, so the token is
        // observed again once the call has returned.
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
    /// Returns the overall bit rate in bits per second, which MediaInfo derives from the size of
    /// the file and its duration.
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
    /// Returns the frame rate of the video stream, preferring the exact fraction MediaInfo
    /// reports over the rounded value.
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

    /// <summary>Reads the size of an image from its codec header without decoding the pixels.</summary>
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
