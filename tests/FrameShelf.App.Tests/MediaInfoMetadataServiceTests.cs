using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using SkiaSharp;

namespace FrameShelf.App.Tests;

public sealed class MediaInfoMetadataServiceTests
{
    [Fact]
    public async Task ExtractReadsTheDimensionsOfAnImage()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("sample.png");
        WritePng(path, 123, 45);
        var service = new MediaInfoMetadataService();

        var metadata = await service.ExtractAsync(path, MediaKind.Image);

        Assert.NotNull(metadata);
        Assert.Equal(123, metadata.Width);
        Assert.Equal(45, metadata.Height);
    }

    [Fact]
    public async Task ExtractReadsThePropertiesOfAVideo()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("tiny.mp4");
        File.WriteAllBytes(path, Convert.FromBase64String(TinyMp4Base64));
        var service = new MediaInfoMetadataService();

        var metadata = await service.ExtractAsync(path, MediaKind.Video);

        Assert.NotNull(metadata);
        Assert.Equal(64, metadata.Width);
        Assert.Equal(64, metadata.Height);
        Assert.NotNull(metadata.Duration);
        Assert.InRange(metadata.Duration.Value.TotalSeconds, 0.9, 1.1);
        Assert.False(string.IsNullOrWhiteSpace(metadata.VideoCodec));
        Assert.False(string.IsNullOrWhiteSpace(metadata.AudioCodec));
        Assert.NotNull(metadata.Bitrate);
        Assert.True(metadata.Bitrate > 0);
        Assert.NotNull(metadata.FrameRate);
        Assert.Equal(10, metadata.FrameRate.Value, 2);
    }

    [Fact]
    public async Task AMissingFileHasNoMetadata()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("missing.mp4");
        var service = new MediaInfoMetadataService();

        Assert.Null(await service.ExtractAsync(path, MediaKind.Video));
    }

    [Fact]
    public async Task ATextFileHasNoMetadata()
    {
        using var workspace = new TempDirectory();
        var path = workspace.CreateFile("notes.txt", "FrameShelf is a media library manager.");
        var service = new MediaInfoMetadataService();

        Assert.Null(await service.ExtractAsync(path, MediaKind.Image));
    }

    [Fact]
    public async Task CancellationIsPropagated()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("tiny.mp4");
        File.WriteAllBytes(path, Convert.FromBase64String(TinyMp4Base64));
        var service = new MediaInfoMetadataService();
        using var cancellation = new CancellationTokenSource();
        cancellation.Cancel();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(
            () => service.ExtractAsync(path, MediaKind.Video, cancellation.Token));
    }

    private static void WritePng(string path, int width, int height)
    {
        using var bitmap = new SKBitmap(width, height);
        using var canvas = new SKCanvas(bitmap);
        canvas.Clear(SKColors.SteelBlue);

        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(SKEncodedImageFormat.Png, 100);
        using var stream = File.Create(path);
        data.SaveTo(stream);
    }

    /// <summary>
    /// A one second 64x64 H.264 clip with an AAC track, produced with
    /// <c>ffmpeg -f lavfi -i testsrc=duration=1:size=64x64:rate=10 ...</c>.
    /// </summary>
    internal const string TinyMp4Base64 =
        "AAAAIGZ0eXBpc29tAAACAGlzb21pc28yYXZjMW1wNDEAAAAIZnJlZQAAFgttZGF03gIATGF2YzYyLjI4LjEwMgACOKVS00bu" +
        "s/aPt8SVdy0SJEiRJINq2natp2radq4ztXGdq2menbFO2Kw7VtO1cZ2rjOVZTlW05VtNixOOxOVZSECECECESUZKMqjKpTJW" +
        "lNdcrq7tzA3YpQJQMDAwMDGzcsssssspuWWWWWWU3LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLL" +
        "LLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLLwA" +
        "AAJVBgX//1HcRem95tlIt5Ys2CDZI+7veDI2NCAtIGNvcmUgMTY1IHIzMjIzTSAwNDgwY2IwIC0gSC4yNjQvTVBFRy00IEFW" +
        "QyBjb2RlYyAtIENvcHlsZWZ0IDIwMDMtMjAyNSAtIGh0dHA6Ly93d3cudmlkZW9sYW4ub3JnL3gyNjQuaHRtbCAtIG9wdGlv" +
        "bnM6IGNhYmFjPTAgcmVmPTEgZGVibG9jaz0wOjA6MCBhbmFseXNlPTA6MCBtZT1kaWEgc3VibWU9MCBwc3k9MSBwc3lfcmQ9" +
        "MS4wMDowLjAwIG1peGVkX3JlZj0wIG1lX3JhbmdlPTE2IGNocm9tYV9tZT0xIHRyZWxsaXM9MCA4eDhkY3Q9MCBjcW09MCBk" +
        "ZWFkem9uZT0yMSwxMSBmYXN0X3Bza2lwPTEgY2hyb21hX3FwX29mZnNldD02IHRocmVhZHM9MiBsb29rYWhlYWRfdGhyZWFk" +
        "cz0xIHNsaWNlZF90aHJlYWRzPTAgbnI9MCBkZWNpbWF0ZT0xIGludGVybGFjZWQ9MCBibHVyYXlfY29tcGF0PTAgY29uc3Ry" +
        "YWluZWRfaW50cmE9MCBiZnJhbWVzPTAgd2VpZ2h0cD0wIGtleWludD0yNTAga2V5aW50X21pbj0xMCBzY2VuZWN1dD0wIGlu" +
        "dHJhX3JlZnJlc2g9MCByYz1jcmYgbWJ0cmVlPTAgY3JmPTQwLjAgcWNvbXA9MC42MCBxcG1pbj0wIHFwbWF4PTY5IHFwc3Rl" +
        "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" +
        "ZGF0YQAAAAEAAAAATGF2ZjYyLjEyLjEwMg==";
}
