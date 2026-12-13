using System.IO;
using FrameShelf.App.Services;
using SkiaSharp;

namespace FrameShelf.App.Tests;

public sealed class ThumbnailFingerprintTests
{
    [Fact]
    public void IdenticalPicturesHaveTheSameFingerprint()
    {
        using var workspace = new TempDirectory();
        var first = Path.Combine(workspace.Path, "a.png");
        var second = Path.Combine(workspace.Path, "b.png");

        WriteGradient(first, 240, 135);
        File.Copy(first, second);

        Assert.True(ThumbnailFingerprint.TryCompute(first, out var left));
        Assert.True(ThumbnailFingerprint.TryCompute(second, out var right));

        Assert.Equal(left, right);
        Assert.Equal(0, ThumbnailFingerprint.Distance(left, right));
        Assert.Equal(100, ThumbnailFingerprint.SimilarityPercent(left, right));
        Assert.True(ThumbnailFingerprint.IsSimilar(left, right));
    }

    [Fact]
    public void TheSamePictureAtAnotherSizeStaysSimilar()
    {
        using var workspace = new TempDirectory();
        var large = Path.Combine(workspace.Path, "large.png");
        var small = Path.Combine(workspace.Path, "small.png");

        WriteGradient(large, 480, 270);
        WriteGradient(small, 96, 54);

        Assert.True(ThumbnailFingerprint.TryCompute(large, out var left));
        Assert.True(ThumbnailFingerprint.TryCompute(small, out var right));

        Assert.True(ThumbnailFingerprint.IsSimilar(left, right));
        Assert.True(ThumbnailFingerprint.SimilarityPercent(left, right) >= ThumbnailFingerprint.SimilarityThresholdPercent);
    }

    [Fact]
    public void DifferentPicturesAreNotSimilar()
    {
        using var workspace = new TempDirectory();
        var gradient = Path.Combine(workspace.Path, "gradient.png");
        var checkerboard = Path.Combine(workspace.Path, "checkerboard.png");

        WriteGradient(gradient, 240, 135);
        WriteCheckerboard(checkerboard, 160);

        Assert.True(ThumbnailFingerprint.TryCompute(gradient, out var left));
        Assert.True(ThumbnailFingerprint.TryCompute(checkerboard, out var right));

        Assert.False(ThumbnailFingerprint.IsSimilar(left, right));
        Assert.True(ThumbnailFingerprint.Distance(left, right) > ThumbnailFingerprint.MaxSimilarDistanceBits);
        Assert.True(ThumbnailFingerprint.SimilarityPercent(left, right) < ThumbnailFingerprint.SimilarityThresholdPercent);
    }

    [Fact]
    public void FramesWithoutStructureCannotBeToldApart()
    {
        // A nearly uniform frame — a black intro, a title card — has no gradient to hash, so two
        // different such frames look the same to this fingerprint. The dialog only reports the
        // similarity; it never deletes on its own.
        using var workspace = new TempDirectory();
        var blue = Path.Combine(workspace.Path, "blue.png");
        var red = Path.Combine(workspace.Path, "red.png");

        WriteUniform(blue, SKColors.SteelBlue);
        WriteUniform(red, SKColors.IndianRed);

        Assert.True(ThumbnailFingerprint.TryCompute(blue, out var left));
        Assert.True(ThumbnailFingerprint.TryCompute(red, out var right));

        Assert.Equal(left, right);
    }

    [Fact]
    public void AFileThatIsNotAnImageIsUnknown()
    {
        using var workspace = new TempDirectory();
        var broken = workspace.CreateFile("broken.png", "not an image");
        var missing = Path.Combine(workspace.Path, "missing.png");

        Assert.False(ThumbnailFingerprint.TryCompute(broken, out _));
        Assert.False(ThumbnailFingerprint.TryCompute(missing, out _));
    }

    [Fact]
    public void DistanceAndPercentageAgree()
    {
        Assert.Equal(64, ThumbnailFingerprint.Distance(0, ulong.MaxValue));
        Assert.Equal(0, ThumbnailFingerprint.SimilarityPercent(0, ulong.MaxValue));
        Assert.Equal(50, ThumbnailFingerprint.SimilarityPercent(0, (1UL << 32) - 1));

        // Exactly at the threshold: still similar; one bit further: not.
        var atThreshold = (1UL << ThumbnailFingerprint.MaxSimilarDistanceBits) - 1;
        var beyond = (1UL << (ThumbnailFingerprint.MaxSimilarDistanceBits + 1)) - 1;

        Assert.True(ThumbnailFingerprint.IsSimilar(0, atThreshold));
        Assert.False(ThumbnailFingerprint.IsSimilar(0, beyond));
        Assert.Equal(
            ThumbnailFingerprint.SimilarityThresholdPercent,
            ThumbnailFingerprint.SimilarityPercent(0, atThreshold));
    }

    private static void WriteGradient(string path, int width, int height)
    {
        using var bitmap = new SKBitmap(width, height);
        using var canvas = new SKCanvas(bitmap);

        using var paint = new SKPaint
        {
            Shader = SKShader.CreateLinearGradient(
                new SKPoint(0, 0),
                new SKPoint(width, 0),
                [SKColors.Black, SKColors.White],
                null,
                SKShaderTileMode.Clamp)
        };

        canvas.DrawRect(0, 0, width, height, paint);
        SavePng(bitmap, path);
    }

    private static void WriteCheckerboard(string path, int size)
    {
        using var bitmap = new SKBitmap(size, size);
        using var canvas = new SKCanvas(bitmap);

        canvas.Clear(SKColors.Black);

        using var paint = new SKPaint { Color = SKColors.White };
        var cell = Math.Max(1, size / 8);

        for (var y = 0; y < size; y += cell)
        {
            for (var x = 0; x < size; x += cell)
            {
                if (((x / cell) + (y / cell)) % 2 == 0)
                {
                    canvas.DrawRect(x, y, cell, cell, paint);
                }
            }
        }

        SavePng(bitmap, path);
    }

    private static void WriteUniform(string path, SKColor color)
    {
        using var bitmap = new SKBitmap(64, 64);
        using var canvas = new SKCanvas(bitmap);
        canvas.Clear(color);
        SavePng(bitmap, path);
    }

    private static void SavePng(SKBitmap bitmap, string path)
    {
        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(SKEncodedImageFormat.Png, 100);
        using var stream = File.Create(path);
        data.SaveTo(stream);
    }
}
