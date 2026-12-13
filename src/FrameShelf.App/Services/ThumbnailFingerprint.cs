using System.IO;
using System.Numerics;
using SkiaSharp;

namespace FrameShelf.App.Services;

/// <summary>
/// Compares two thumbnails by their content with a difference hash (dHash).
/// </summary>
/// <remarks>
/// <para>
/// The thumbnail is scaled to 9×8 greyscale pixels and every pixel is compared with its right
/// neighbour, which gives a 64 bit fingerprint of the coarse structure of the frame. The hash ignores
/// the exact resolution, compression artifacts and moderate brightness changes, so two copies of the
/// same video — or a re-encoded and slightly cropped one — produce the same or a very close hash,
/// while unrelated videos differ in many bits.
/// </para>
/// <para>
/// Only one frame per video is available: the thumbnail. That is enough to tell copies of the same
/// clip apart from different videos with a similar length, but it is not a proof of equality — a
/// video that starts with the same logo as another one still hashes alike. The distance is therefore
/// shown as a percentage and never used to delete anything by itself.
/// </para>
/// </remarks>
public static class ThumbnailFingerprint
{
    /// <summary>Number of bits of a fingerprint; the similarity is measured against this.</summary>
    public const int HashBits = 64;

    /// <summary>
    /// Largest Hamming distance that still counts as "the same picture": 10 of 64 bits, i.e. at least
    /// 84 % of the bits agree. Copies usually differ in 0–4 bits, unrelated frames in 20 or more.
    /// </summary>
    public const int MaxSimilarDistanceBits = 10;

    /// <summary>Smallest similarity percentage that still counts as "the same picture".</summary>
    public static int SimilarityThresholdPercent { get; } =
        SimilarityPercent(0, (1UL << MaxSimilarDistanceBits) - 1);

    private const int Width = 9;
    private const int Height = 8;

    /// <summary>
    /// Computes the fingerprint of an image file. Returns false when the file cannot be decoded, so a
    /// broken thumbnail never makes the comparison fail.
    /// </summary>
    public static bool TryCompute(string imagePath, out ulong hash)
    {
        hash = 0;

        if (string.IsNullOrWhiteSpace(imagePath) || !File.Exists(imagePath))
        {
            return false;
        }

        try
        {
            using var stream = new FileStream(
                imagePath,
                FileMode.Open,
                FileAccess.Read,
                FileShare.ReadWrite | FileShare.Delete);

            using var codec = SKCodec.Create(stream);

            if (codec is null)
            {
                return false;
            }

            using var source = SKBitmap.Decode(codec);

            return source is not null && TryCompute(source, out hash);
        }
        catch (Exception)
        {
            // A thumbnail that cannot be read is simply unknown; the duration comparison still holds.
            return false;
        }
    }

    /// <summary>Computes the fingerprint of an already decoded bitmap.</summary>
    internal static bool TryCompute(SKBitmap source, out ulong hash)
    {
        ArgumentNullException.ThrowIfNull(source);
        hash = 0;

        try
        {
            using var scaled = new SKBitmap(
                new SKImageInfo(Width, Height, SKColorType.Rgba8888, SKAlphaType.Opaque));

            using (var canvas = new SKCanvas(scaled))
            {
                canvas.Clear(SKColors.White);

                using var paint = new SKPaint { IsAntialias = true };
                canvas.DrawBitmap(
                    source,
                    new SKRect(0, 0, Width, Height),
                    new SKSamplingOptions(SKFilterMode.Linear),
                    paint);
            }

            var luminance = new int[Width * Height];

            for (var y = 0; y < Height; y++)
            {
                for (var x = 0; x < Width; x++)
                {
                    var color = scaled.GetPixel(x, y);
                    luminance[(y * Width) + x] = ((color.Red * 299) + (color.Green * 587) + (color.Blue * 114)) / 1000;
                }
            }

            var bits = 0UL;

            for (var y = 0; y < Height; y++)
            {
                for (var x = 0; x < Width - 1; x++)
                {
                    if (luminance[(y * Width) + x] > luminance[(y * Width) + x + 1])
                    {
                        bits |= 1UL << ((y * (Width - 1)) + x);
                    }
                }
            }

            hash = bits;
            return true;
        }
        catch (Exception)
        {
            return false;
        }
    }

    /// <summary>Number of fingerprint bits in which the two images differ.</summary>
    public static int Distance(ulong left, ulong right) => BitOperations.PopCount(left ^ right);

    /// <summary>How much of the fingerprint agrees, in percent.</summary>
    public static int SimilarityPercent(ulong left, ulong right) =>
        (int)Math.Round(
            (HashBits - Distance(left, right)) * 100.0 / HashBits,
            MidpointRounding.AwayFromZero);

    /// <summary>True when the two fingerprints describe the same picture.</summary>
    public static bool IsSimilar(ulong left, ulong right) =>
        Distance(left, right) <= MaxSimilarDistanceBits;
}
