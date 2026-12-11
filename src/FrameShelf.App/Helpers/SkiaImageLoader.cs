using System.IO;
using SkiaSharp;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Decodes images for the preview panel. Large pictures are decoded with a sample size so that
/// their long side stays within a pixel limit instead of loading the full resolution.
/// </summary>
internal static class SkiaImageLoader
{
    /// <summary>Upper bound for the sample size; it also stops codecs that never shrink.</summary>
    private const float MaxSampleSize = 64f;

    /// <summary>
    /// Loads the image at the given path. Returns null when the file cannot be decoded; the
    /// encoded origin tells the caller how the pixels have to be rotated for display.
    /// </summary>
    public static (SKBitmap? Bitmap, SKEncodedOrigin Origin) Load(string path, int maxPixels)
    {
        try
        {
            using var stream = new FileStream(
                path,
                FileMode.Open,
                FileAccess.Read,
                FileShare.ReadWrite | FileShare.Delete);

            using var codec = SKCodec.Create(stream);

            if (codec is null)
            {
                return (null, SKEncodedOrigin.TopLeft);
            }

            var origin = codec.EncodedOrigin;
            var info = codec.Info;

            if (info.Width <= 0 || info.Height <= 0)
            {
                return (null, origin);
            }

            if (info.Width <= maxPixels && info.Height <= maxPixels)
            {
                return (SKBitmap.Decode(codec), origin);
            }

            var sampleSize = GetSampleSize(codec, maxPixels);
            var scaled = codec.GetScaledDimensions(sampleSize);

            if (scaled.Width <= 0 || scaled.Height <= 0)
            {
                return (null, origin);
            }

            var decodeInfo = new SKImageInfo(scaled.Width, scaled.Height, info.ColorType, info.AlphaType);
            var bitmap = new SKBitmap(decodeInfo);
            var result = codec.GetPixels(decodeInfo, bitmap.GetPixels());

            if (result is not (SKCodecResult.Success or SKCodecResult.IncompleteInput))
            {
                bitmap.Dispose();
                return (null, origin);
            }

            return (bitmap, origin);
        }
        catch (Exception)
        {
            return (null, SKEncodedOrigin.TopLeft);
        }
    }

    /// <summary>
    /// Returns the largest power of two sample size that still decodes at least the requested size.
    /// </summary>
    private static float GetSampleSize(SKCodec codec, int maxPixels)
    {
        var sampleSize = 1f;

        while (sampleSize < MaxSampleSize)
        {
            var next = sampleSize * 2;
            var scaled = codec.GetScaledDimensions(next);

            // Codecs without support for scaled decoding always report the original size.
            if (scaled.Width >= maxPixels
                && scaled.Height >= maxPixels
                && (scaled.Width < codec.Info.Width || scaled.Height < codec.Info.Height))
            {
                sampleSize = next;
                continue;
            }

            return sampleSize;
        }

        return sampleSize;
    }
}
