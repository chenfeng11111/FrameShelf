using System.IO;
using SkiaSharp;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 将动态图片（GIF、动态 WebP、APNG 等）解码为预览面板播放的帧。编解码器会把每一帧合成到
/// 前一帧之上，因此各帧按顺序解码到同一个缓冲区，再从中复制出来。无法装入
/// <see cref="FrameMemoryBudget"/> 的动画会以更小的尺寸解码，而超长的动画只保留其前
/// <see cref="MaxFrames"/> 帧。
/// </summary>
internal static class AnimatedImageLoader
{
    /// <summary>内存中保留的帧数上限。</summary>
    public const int MaxFrames = 300;

    /// <summary>解码后各帧的内存预算，单位为字节。</summary>
    public const long FrameMemoryBudget = 256L * 1024 * 1024;

    /// <summary>单帧解码后的最长边；更大的动画会被缩小。</summary>
    public const int MaxFramePixels = 2048;

    /// <summary>每个解码像素的字节数；用于内存预算。</summary>
    private const int BytesPerPixel = 4;

    /// <summary>低于该缩放比例后预算已无法满足；此时帧按原样保留。</summary>
    private const double MinimumScale = 0.02;

    /// <summary>
    /// 加载动态图片的各帧。当文件无法解码、不是动态图片，或没能生成任何一帧时，返回 null。
    /// </summary>
    /// <param name="path">要解码的图片文件。</param>
    /// <param name="maxPixels">各帧被缩小到的最大边长。</param>
    /// <param name="cancellationToken">在帧与帧之间取消解码。</param>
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

            // 在解码各帧之前读取；编解码器可能因此需要回退流的位置。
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
                // 第一帧可能只覆盖画布的一部分；其余部分初始为透明。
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

                // 提前停止的解码会留下不完整的动画；它永远不会被显示。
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
    /// 返回各帧解码后的尺寸：即请求的最长边，并进一步缩小，直到所有帧都能装入
    /// <see cref="FrameMemoryBudget"/>。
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

    /// <summary>从解码缓冲区中复制出合成后的帧，必要时将其缩小。</summary>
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
    /// 将编解码器的重复次数转换为要播放的遍数。GIF 的循环次数为 n 时表示「播放 n + 1 次」；
    /// -1 表示无限循环。
    /// </summary>
    private static int GetPlayCount(int repetitionCount) =>
        repetitionCount is < 0 or >= AnimatedImage.InfinitePlayCount
            ? AnimatedImage.InfinitePlayCount
            : repetitionCount + 1;
}