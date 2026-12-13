using System.IO;
using System.Numerics;
using SkiaSharp;

namespace FrameShelf.App.Services;

/// <summary>
/// 用差值哈希（dHash）按内容比较两张缩略图。
/// </summary>
/// <remarks>
/// <para>
/// 把缩略图缩放到 9×8 的灰度像素，再将每个像素与其右侧相邻像素比较，得到一个描述画面粗略结构的
/// 64 位指纹。该哈希忽略精确分辨率、压缩伪影和轻微的亮度变化，因此同一视频的两份副本——或重编码
/// 并轻微裁剪过的副本——会产生相同或非常接近的哈希，而互不相关的视频会在许多位上不同。
/// </para>
/// <para>
/// 每个视频只有一帧可用，即缩略图。这足以把同一段素材的副本与时长相近的不同视频区分开，但并不构成
/// 同一性的证明：如果两个视频开头用的是同一个 Logo，它们的哈希依然会相近。因此哈希距离只以百分比
/// 的形式展示，绝不会单独用来删除任何内容。
/// </para>
/// </remarks>
public static class ThumbnailFingerprint
{
    /// <summary>指纹的位数；相似度以它为基准计算。</summary>
    public const int HashBits = 64;

    /// <summary>
    /// 仍可算作「同一张图」的最大汉明距离：64 位中的 10 位，即至少 84% 的位一致。
    /// 副本通常相差 0 到 4 位，无关帧则相差 20 位以上。
    /// </summary>
    public const int MaxSimilarDistanceBits = 10;

    /// <summary>仍可算作「同一张图」的最小相似度百分比。</summary>
    public static int SimilarityThresholdPercent { get; } =
        SimilarityPercent(0, (1UL << MaxSimilarDistanceBits) - 1);

    private const int Width = 9;
    private const int Height = 8;

    /// <summary>
    /// 计算图片文件的指纹。文件无法解码时返回 false，这样损坏的缩略图不会让比较失败。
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
            // 读不出来的缩略图只是未知，时长比较依然有效。
            return false;
        }
    }

    /// <summary>计算已解码位图的指纹。</summary>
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

    /// <summary>两张图片的指纹相差的位数。</summary>
    public static int Distance(ulong left, ulong right) => BitOperations.PopCount(left ^ right);

    /// <summary>指纹的一致程度，以百分比表示。</summary>
    public static int SimilarityPercent(ulong left, ulong right) =>
        (int)Math.Round(
            (HashBits - Distance(left, right)) * 100.0 / HashBits,
            MidpointRounding.AwayFromZero);

    /// <summary>两个指纹描述同一张图时为 true。</summary>
    public static bool IsSimilar(ulong left, ulong right) =>
        Distance(left, right) <= MaxSimilarDistanceBits;
}
