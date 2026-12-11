using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class PreviewVolumeTests
{
    [Fact]
    public void UpAndDownChangeTheVolumeByOneStep()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());
        var initial = preview.Volume;

        preview.VolumeUp();
        Assert.Equal(initial + PreviewViewModel.VolumeStep, preview.Volume);

        preview.VolumeDown();
        Assert.Equal(initial, preview.Volume);
    }

    [Fact]
    public void VolumeStaysBetweenZeroAndHundred()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());

        preview.Volume = 3;
        preview.VolumeDown();
        Assert.Equal(0, preview.Volume);

        preview.Volume = 98;
        preview.VolumeUp();
        Assert.Equal(100, preview.Volume);

        preview.VolumeUp();
        Assert.Equal(100, preview.Volume);
    }

    [Fact]
    public void RaisingTheVolumeCancelsMuteButLoweringItKeepsMute()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());

        preview.IsMuted = true;
        preview.VolumeDown();
        Assert.True(preview.IsMuted);

        preview.VolumeUp();
        Assert.False(preview.IsMuted);
    }

    [Fact]
    public void TheVolumeStepIsFive() => Assert.Equal(5, PreviewViewModel.VolumeStep);
}