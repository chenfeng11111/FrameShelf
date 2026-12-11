using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using SkiaSharp;

namespace FrameShelf.App.Tests;

public sealed class ThumbnailGeneratorTests
{
    [Theory]
    [InlineData("png", 2000, 1500)]
    [InlineData("bmp", 1200, 900)]
    [InlineData("jpeg", 300, 200)]
    public async Task SkiaGeneratorFitsImagesIntoTheThumbnailBox(string format, int width, int height)
    {
        using var workspace = new TempDirectory();
        var source = workspace.Combine("image." + format);
        var destination = workspace.Combine("thumb.tmp");

        if (format == "bmp")
        {
            // Skia decodes BMP files but cannot encode them, so the fixture is written by hand.
            WriteBmp(source, width, height);
        }
        else
        {
            WriteImage(source, format == "png" ? SKEncodedImageFormat.Png : SKEncodedImageFormat.Jpeg, width, height);
        }

        var generator = new SkiaImageThumbnailGenerator();
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20));

        var produced = await generator.TryGenerateAsync(
            new ThumbnailRequest(source, destination, MediaKind.Image, null),
            timeout.Token);

        Assert.True(produced);

        using var thumbnail = SKBitmap.Decode(destination);

        Assert.NotNull(thumbnail);
        Assert.True(thumbnail.Width <= 480 && thumbnail.Height <= 480);

        // Large pictures fill the box on their long side; small ones are never enlarged.
        Assert.Equal(Math.Min(480, Math.Max(width, height)), Math.Max(thumbnail.Width, thumbnail.Height));
    }

    [Fact]
    public async Task SkiaGeneratorReportsFailureForAFileThatIsNotAnImage()
    {
        using var workspace = new TempDirectory();
        var source = workspace.CreateFile("notes.txt", "not an image");
        var destination = workspace.Combine("thumb.tmp");

        var generator = new SkiaImageThumbnailGenerator();

        var produced = await generator.TryGenerateAsync(
            new ThumbnailRequest(source, destination, MediaKind.Image, null),
            CancellationToken.None);

        Assert.False(produced);
        Assert.False(File.Exists(destination));
    }

    private static void WriteImage(string path, SKEncodedImageFormat format, int width, int height)
    {
        using var bitmap = new SKBitmap(
            new SKImageInfo(width, height, SKColorType.Rgb888x, SKAlphaType.Opaque));

        using (var canvas = new SKCanvas(bitmap))
        {
            canvas.Clear(SKColors.SteelBlue);
            canvas.DrawCircle(
                width / 2f,
                height / 2f,
                Math.Min(width, height) / 4f,
                new SKPaint { Color = SKColors.Orange });
        }

        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(format, 90);
        using var stream = File.Create(path);

        data.SaveTo(stream);
    }

    /// <summary>Writes an uncompressed 24-bit BMP with bottom-up rows.</summary>
    private static void WriteBmp(string path, int width, int height)
    {
        var rowSize = ((width * 3) + 3) / 4 * 4;
        var pixelDataSize = rowSize * height;
        var bytes = new byte[54 + pixelDataSize];

        bytes[0] = (byte)'B';
        bytes[1] = (byte)'M';
        WriteInt32(bytes, 2, bytes.Length);
        WriteInt32(bytes, 10, 54);
        WriteInt32(bytes, 14, 40);
        WriteInt32(bytes, 18, width);
        WriteInt32(bytes, 22, height);
        bytes[26] = 1;
        bytes[28] = 24;
        WriteInt32(bytes, 34, pixelDataSize);
        WriteInt32(bytes, 38, 2835);
        WriteInt32(bytes, 42, 2835);

        for (var y = 0; y < height; y++)
        {
            for (var x = 0; x < width; x++)
            {
                var offset = 54 + ((height - 1 - y) * rowSize) + (x * 3);
                bytes[offset] = (byte)(x * 255 / width);
                bytes[offset + 1] = (byte)(y * 255 / height);
                bytes[offset + 2] = 200;
            }
        }

        File.WriteAllBytes(path, bytes);
    }

    private static void WriteInt32(byte[] buffer, int offset, int value)
    {
        buffer[offset] = (byte)value;
        buffer[offset + 1] = (byte)(value >> 8);
        buffer[offset + 2] = (byte)(value >> 16);
        buffer[offset + 3] = (byte)(value >> 24);
    }
}
