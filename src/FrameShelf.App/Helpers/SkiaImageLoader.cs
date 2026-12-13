using System.IO;
using SkiaSharp;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 为预览面板解码图片。较大的图片会按采样尺寸解码，使其长边保持在像素上限之内，
/// 而不是加载完整分辨率。
/// </summary>
internal static class SkiaImageLoader
{
    /// <summary>采样尺寸的上限；它也能拦住那些从不缩小的编解码器。</summary>
    private const float MaxSampleSize = 64f;

    /// <summary>
    /// 加载指定路径的图片。文件无法解码时返回 null；编码方向会告知调用方显示时需要如何
    /// 旋转像素。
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
    /// 返回仍能至少解码到所需尺寸的最大 2 的幂采样尺寸。
    /// </summary>
    private static float GetSampleSize(SKCodec codec, int maxPixels)
    {
        var sampleSize = 1f;

        while (sampleSize < MaxSampleSize)
        {
            var next = sampleSize * 2;
            var scaled = codec.GetScaledDimensions(next);

            // 不支持缩放解码的编解码器总是报告原始尺寸。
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
