using System.IO;
using SkiaSharp;

namespace FrameShelf.App.Services;

/// <summary>
/// Creates thumbnails of image files with SkiaSharp. The image is decoded with a sample size so
/// that only a fraction of the pixels is read, and it is scaled into a 480 pixel box without
/// enlarging it.
/// </summary>
internal sealed class SkiaImageThumbnailGenerator : IThumbnailGenerator
{
    private const int ThumbnailSize = 480;
    private const int JpegQuality = 85;

    /// <summary>Upper bound for the sample size; it also stops codecs that never shrink.</summary>
    private const float MaxSampleSize = 64f;

    /// <inheritdoc />
    public Task<bool> TryGenerateAsync(ThumbnailRequest request, CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(request);

        cancellationToken.ThrowIfCancellationRequested();

        return Task.FromResult(WriteThumbnail(request, cancellationToken));
    }

    private static bool WriteThumbnail(ThumbnailRequest request, CancellationToken cancellationToken)
    {
        try
        {
            using var stream = new FileStream(
                request.SourcePath,
                FileMode.Open,
                FileAccess.Read,
                FileShare.ReadWrite | FileShare.Delete);

            using var codec = SKCodec.Create(stream);

            if (codec is null)
            {
                return false;
            }

            var info = codec.Info;

            if (info.Width <= 0 || info.Height <= 0)
            {
                return false;
            }

            var (targetWidth, targetHeight) = GetTargetSize(info.Width, info.Height);
            var sampleSize = GetSampleSize(codec, targetWidth, targetHeight);
            var scaled = codec.GetScaledDimensions(sampleSize);

            if (scaled.Width <= 0 || scaled.Height <= 0)
            {
                return false;
            }

            cancellationToken.ThrowIfCancellationRequested();

            var decodeInfo = new SKImageInfo(scaled.Width, scaled.Height, info.ColorType, info.AlphaType);

            using var decoded = new SKBitmap(decodeInfo);

            var result = codec.GetPixels(decodeInfo, decoded.GetPixels());

            if (result is not (SKCodecResult.Success or SKCodecResult.IncompleteInput))
            {
                return false;
            }

            cancellationToken.ThrowIfCancellationRequested();

            using var thumbnail = Fit(decoded, targetWidth, targetHeight);
            using var image = SKImage.FromBitmap(thumbnail);
            using var data = image.Encode(SKEncodedImageFormat.Jpeg, JpegQuality);

            if (data is null)
            {
                return false;
            }

            using var output = new FileStream(
                request.DestinationPath,
                FileMode.Create,
                FileAccess.Write,
                FileShare.None);

            data.SaveTo(output);

            return true;
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            return false;
        }
    }

    /// <summary>
    /// Returns the size the thumbnail should have; small images keep their own size.
    /// </summary>
    private static (int Width, int Height) GetTargetSize(int width, int height)
    {
        var scale = Math.Min(
            1.0,
            Math.Min((double)ThumbnailSize / width, (double)ThumbnailSize / height));

        return (
            Math.Max(1, (int)Math.Round(width * scale, MidpointRounding.AwayFromZero)),
            Math.Max(1, (int)Math.Round(height * scale, MidpointRounding.AwayFromZero)));
    }

    /// <summary>
    /// Returns the largest power of two sample size that still decodes at least the target size.
    /// </summary>
    private static float GetSampleSize(SKCodec codec, int targetWidth, int targetHeight)
    {
        var sampleSize = 1f;

        while (sampleSize < MaxSampleSize)
        {
            var next = sampleSize * 2;
            var scaled = codec.GetScaledDimensions(next);

            // Codecs without support for scaled decoding always report the original size.
            if (scaled.Width >= targetWidth
                && scaled.Height >= targetHeight
                && (scaled.Width < codec.Info.Width || scaled.Height < codec.Info.Height))
            {
                sampleSize = next;
                continue;
            }

            return sampleSize;
        }

        return sampleSize;
    }

    /// <summary>
    /// Scales the decoded image into the target size on an opaque background.
    /// </summary>
    private static SKBitmap Fit(SKBitmap source, int targetWidth, int targetHeight)
    {
        var target = new SKBitmap(
            new SKImageInfo(targetWidth, targetHeight, SKColorType.Rgb888x, SKAlphaType.Opaque));

        using var canvas = new SKCanvas(target);
        canvas.Clear(SKColors.White);

        using var paint = new SKPaint { IsAntialias = true };
        canvas.DrawBitmap(
            source,
            new SKRect(0, 0, targetWidth, targetHeight),
            new SKSamplingOptions(SKFilterMode.Linear),
            paint);

        return target;
    }
}
