using FrameShelf.App.Helpers;
using SkiaSharp;

namespace FrameShelf.App.Tests;

public sealed class AnimatedImageLoaderTests
{
    [Theory]
    [InlineData(SKEncodedImageFormat.Png, "still.png")]
    [InlineData(SKEncodedImageFormat.Jpeg, "still.jpg")]
    [InlineData(SKEncodedImageFormat.Webp, "still.webp")]
    public void StillImagesAreNotAnimated(SKEncodedImageFormat format, string fileName)
    {
        using var workspace = new TempDirectory();
        using var bitmap = new SKBitmap(8, 8);
        using (var canvas = new SKCanvas(bitmap))
        {
            canvas.Clear(SKColors.CornflowerBlue);
        }

        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(format, 90);

        var path = workspace.CreateFile(fileName, data.ToArray());

        Assert.Null(AnimatedImageLoader.Load(path, 512));
    }

    [Fact]
    public void AnAnimatedGifIsDecodedIntoFrames()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "animation.gif",
            TestGif.Create(4, 4, [TestGif.Solid(4, 4, TestGif.Red, 100), TestGif.Solid(4, 4, TestGif.Green, 200)]));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);
        Assert.Equal(2, animation!.Frames.Count);
        Assert.Equal(TimeSpan.FromMilliseconds(100), animation.Durations[0]);
        Assert.Equal(TimeSpan.FromMilliseconds(200), animation.Durations[1]);
        Assert.Equal(255, animation.Frames[0].GetPixel(0, 0).Red);
        Assert.Equal(255, animation.Frames[1].GetPixel(0, 0).Green);
        Assert.Equal(4, animation.Frames[0].Width);
        Assert.Equal(4, animation.Frames[1].Height);
    }

    [Fact]
    public void FramesContainTheCompositionOfTheirPredecessors()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "moving.gif",
            TestGif.Create(
                8,
                4,
                [
                    TestGif.Solid(8, 4, TestGif.Red),
                    TestGif.Solid(2, 2, TestGif.Green, left: 6, top: 2)
                ]));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);

        var second = animation!.Frames[1];

        Assert.Equal(255, second.GetPixel(0, 0).Red);
        Assert.Equal(255, second.GetPixel(6, 2).Green);
    }

    [Fact]
    public void AStillGifIsNotAnimated()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile("still.gif", TestGif.Create(4, 4, [TestGif.Solid(4, 4, TestGif.Red)]));

        Assert.Null(AnimatedImageLoader.Load(path, 512));
    }

    [Fact]
    public void ShortFrameDelaysUseTheBrowserFallback()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "fast.gif",
            TestGif.Create(
                4,
                4,
                [
                    TestGif.Solid(4, 4, TestGif.Red, delayMilliseconds: 0),
                    TestGif.Solid(4, 4, TestGif.Green, delayMilliseconds: 10)
                ]));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);
        Assert.All(animation!.Durations, duration => Assert.Equal(TimeSpan.FromMilliseconds(100), duration));
    }

    [Fact]
    public void AFiniteLoopCountPlaysOneExtraPass()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "loop.gif",
            TestGif.Create(
                4,
                4,
                [TestGif.Solid(4, 4, TestGif.Red), TestGif.Solid(4, 4, TestGif.Green)],
                loopCount: 2));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);
        Assert.Equal(3, animation!.PlayCount);
    }

    [Fact]
    public void AFileWithoutLoopExtensionPlaysOnce()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "once.gif",
            TestGif.Create(
                4,
                4,
                [TestGif.Solid(4, 4, TestGif.Red), TestGif.Solid(4, 4, TestGif.Green)],
                loopCount: null));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);
        Assert.Equal(1, animation!.PlayCount);
    }

    [Fact]
    public void FramesAreScaledDownToTheDecodeLimit()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "wide.gif",
            TestGif.Create(
                200,
                100,
                [TestGif.Solid(200, 100, TestGif.Red), TestGif.Solid(200, 100, TestGif.Green)]));

        using var animation = AnimatedImageLoader.Load(path, 50);

        Assert.NotNull(animation);
        Assert.Equal(50, animation!.Frames[0].Width);
        Assert.Equal(25, animation.Frames[0].Height);
        Assert.All(animation.Frames, frame => Assert.Equal(50, frame.Width));
    }

    [Fact]
    public void OnlyTheFirstFramesOfAVeryLongAnimationAreKept()
    {
        using var workspace = new TempDirectory();

        var frames = Enumerable
            .Range(0, AnimatedImageLoader.MaxFrames + 5)
            .Select(index => TestGif.Solid(2, 2, index % 2 == 0 ? TestGif.Red : TestGif.Green))
            .ToArray();

        var path = workspace.CreateFile("long.gif", TestGif.Create(2, 2, frames));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);
        Assert.Equal(AnimatedImageLoader.MaxFrames, animation!.Frames.Count);
    }

    [Fact]
    public void AMissingFileReturnsNull()
    {
        using var workspace = new TempDirectory();

        Assert.Null(AnimatedImageLoader.Load(workspace.Combine("missing.gif"), 512));
    }

    [Fact]
    public void ACorruptFileReturnsNull()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile("broken.gif", "this is not a gif");

        Assert.Null(AnimatedImageLoader.Load(path, 512));
    }

    [Fact]
    public void CancellationStopsTheDecode()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "animation.gif",
            TestGif.Create(4, 4, [TestGif.Solid(4, 4, TestGif.Red), TestGif.Solid(4, 4, TestGif.Green)]));

        using var cancellation = new CancellationTokenSource();
        cancellation.Cancel();

        Assert.Throws<OperationCanceledException>(() => AnimatedImageLoader.Load(path, 512, cancellation.Token));
    }

    [Fact]
    public void FramesReportTheirStartInsideTheCycle()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile(
            "animation.gif",
            TestGif.Create(
                4,
                4,
                [
                    TestGif.Solid(4, 4, TestGif.Red, 100),
                    TestGif.Solid(4, 4, TestGif.Green, 200)
                ]));

        using var animation = AnimatedImageLoader.Load(path, 512);

        Assert.NotNull(animation);
        Assert.Equal(TimeSpan.Zero, animation!.GetFrameStart(0));
        Assert.Equal(TimeSpan.FromMilliseconds(100), animation.GetFrameStart(1));
        Assert.Equal(TimeSpan.FromMilliseconds(300), animation.GetFrameStart(2));
        Assert.Equal(TimeSpan.FromMilliseconds(300), animation.CycleDuration);
    }
}