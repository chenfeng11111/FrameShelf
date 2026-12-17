using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class PreviewSelectionTests
{
    [Fact]
    public void VideoFileCachingDefaultsToThreeSeconds() =>
        Assert.Equal(3000, PreviewViewModel.FileCachingMs);

    [Fact]
    public async Task ShowingAVideoDoesNotStartPlaybackAndReadsDurationFromMetadata()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "clip.mp4"), "video");
        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("clip.mp4", "clip.mp4", kind: MediaKind.Video)]));

        await store.SaveMetadataAsync(video.Id, new MediaMetadata { Duration = TimeSpan.FromSeconds(95) });

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);

        // 选中视频只显示封面：不创建播放器、不开始播放。
        Assert.Null(preview.Player);
        Assert.False(preview.IsPlaying);
        Assert.False(preview.ShowVideo);
        Assert.True(preview.ShowImage);

        await WaitUntilAsync(() => preview.TimeText == "00:00 / 01:35");

        Assert.Equal("00:00 / 01:35", preview.TimeText);
    }

    [Fact]
    public async Task StoppingResetsPositionAndKeepsTheMetadataDuration()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "clip.mp4"), "video");
        var video = Assert.Single(await store.AddMediaAsync(
            [TestRecords.Library("clip.mp4", "clip.mp4", kind: MediaKind.Video)]));

        await store.SaveMetadataAsync(video.Id, new MediaMetadata { Duration = TimeSpan.FromSeconds(95) });

        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.AttachStore(store);
        preview.Show(library, video);

        await WaitUntilAsync(() => preview.TimeText == "00:00 / 01:35");

        preview.StopPlaybackCommand.Execute(null);

        Assert.False(preview.IsPlaying);
        Assert.False(preview.ShowVideo);
        Assert.Equal("00:00 / 01:35", preview.TimeText);
    }

    private static async Task WaitUntilAsync(Func<bool> condition)
    {
        var deadline = DateTime.UtcNow.AddSeconds(5);

        while (!condition())
        {
            if (DateTime.UtcNow > deadline)
            {
                Assert.Fail("等待条件超时。");
            }

            await Task.Delay(10);
        }
    }
}
