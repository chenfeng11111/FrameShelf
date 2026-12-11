using System.IO;
using SkiaSharp;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Decodes animated images (GIF, animated WebP, APNG, ...) into the frames the preview panel plays.
/// The codec composites every frame onto the previous one, so the frames are decoded in order into a
/// single buffer and copied out of it. Animations that would not fit into
/// <see cref="FrameMemoryBudget"/> are decoded at a smaller size and very long animations keep only
/// their first <see cref="MaxFrames"/> frames.
/// </summary>
internal static class AnimatedImageLoader
{
    /// <summary>Upper bound for the frames kept in memory.</summary>
    public const int MaxFrames = 300;

    /// <summary>Memory budget for the decoded frames, in bytes.</summary>
    public const long FrameMemoryBudget = 256L * 1024 * 1024;

    /// <summary>Longest side of a decoded frame; larger animations are scaled down.</summary>
    public const int MaxFramePixels = 2048;

    /// <summary>Bytes per decoded pixel; used for the memory budget.</summary>
    private const int BytesPerPixel = 4;

    /// <summary>Scale below which a budget cannot be satisfied any more; frames are then kept as they are.</summary>
    private const double MinimumScale = 0.02;

    /// <summary>
    /// Loads the frames of an animated image. Returns null when the file cannot be decoded, is not
    /// animated, or when no frame could be produced.
    /// </summary>
    /// <param name="path">Image file to decode.</param>
    /// <param name="maxPixels">Longest side frames are scaled down to.</param>
    /// <param name="cancellationToken">Cancels the decoding between frames.</param>
    public static AnimatedImage? Load(string path, int maxPixels, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrEmpty(path);

        if (maxPixels <= 0)
        {
            return null;
        }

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
                return null;
            }

            var info = codec.Info;
            var frameInfo = codec.FrameInfo;

            if (info.Width <= 0 || info.Height <= 0 || frameInfo is null)
            {
                return null;
            }

            // Read before the frames are decoded; the codec may have to rewind the stream for it.
            var repetitionCount = codec.RepetitionCount;
            var frameCount = Math.Min(Math.Min(codec.FrameCount, frameInfo.Length), MaxFrames);

            if (frameCount <= 1)
            {
                return null;
            }

            var (targetWidth, targetHeight) = GetTargetSize(
                info.Width,
                info.Height,
                Math.Min(maxPixels, MaxFramePixels),
                frameCount);

            var durations = new TimeSpan[frameCount];

            for (var frame = 0; frame < frameCount; frame++)
            {
                durations[frame] = AnimatedImage.NormalizeDuration(frameInfo[frame].Duration);
            }

            var frames = new List<SKBitmap>(frameCount);
            var buffer = new SKBitmap(new SKImageInfo(info.Width, info.Height, info.ColorType, info.AlphaType));

            try
            {
                // The first frame may cover only a part of the canvas; the rest starts out transparent.
                buffer.Erase(SKColors.Transparent);

                for (var frame = 0; frame < frameCount; frame++)
                {
                    cancellationToken.ThrowIfCancellationRequested();

                    var result = codec.GetPixels(info, buffer.GetPixels(), new SKCodecOptions(frame));

                    if (result is not (SKCodecResult.Success or SKCodecResult.IncompleteInput))
                    {
                        return null;
                    }

                    frames.Add(CopyFrame(buffer, targetWidth, targetHeight));
                }
            }
            finally
            {
                buffer.Dispose();

                // A decode that stopped early leaves a partial animation behind; it is never shown.
                if (frames.Count != frameCount)
                {
                    foreach (var frame in frames)
                    {
                        frame.Dispose();
                    }

                    frames.Clear();
                }
            }

            return new AnimatedImage(
                frames,
                durations,
                GetPlayCount(repetitionCount),
                codec.EncodedOrigin);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            return null;
        }
    }

    /// <summary>
    /// Returns the size frames are decoded to: the requested longest side, shrunk further until all
    /// frames fit into <see cref="FrameMemoryBudget"/>.
    /// </summary>
    private static (int Width, int Height) GetTargetSize(
        int width,
        int height,
        int maxPixels,
        int frameCount)
    {
        var scale = Math.Min(1.0, (double)maxPixels / Math.Max(width, height));
        var budgetPixels = (double)FrameMemoryBudget / BytesPerPixel;

        while (scale > MinimumScale
               && Math.Max(1, Math.Round(width * scale, MidpointRounding.AwayFromZero))
               * Math.Max(1, Math.Round(height * scale, MidpointRounding.AwayFromZero))
               * frameCount
               > budgetPixels)
        {
            scale *= 0.75;
        }

        return (
            Math.Max(1, (int)Math.Round(width * scale, MidpointRounding.AwayFromZero)),
            Math.Max(1, (int)Math.Round(height * scale, MidpointRounding.AwayFromZero)));
    }

    /// <summary>Copies a composed frame out of the decode buffer, scaling it down when needed.</summary>
    private static SKBitmap CopyFrame(SKBitmap buffer, int width, int height)
    {
        if (buffer.Width == width && buffer.Height == height)
        {
            return buffer.Copy();
        }

        var frame = new SKBitmap(new SKImageInfo(width, height, SKColorType.Bgra8888, SKAlphaType.Premul));

        using (var canvas = new SKCanvas(frame))
        {
            canvas.Clear(SKColors.Transparent);
            canvas.DrawBitmap(
                buffer,
                new SKRect(0, 0, width, height),
                new SKSamplingOptions(SKFilterMode.Linear),
                null);
        }

        return frame;
    }

    /// <summary>
    /// Converts the codec repetition count into the number of passes to play. A GIF loop count of n
    /// means "play n + 1 times"; -1 is the infinite loop.
    /// </summary>
    private static int GetPlayCount(int repetitionCount) =>
        repetitionCount is < 0 or >= AnimatedImage.InfinitePlayCount
            ? AnimatedImage.InfinitePlayCount
            : repetitionCount + 1;
}