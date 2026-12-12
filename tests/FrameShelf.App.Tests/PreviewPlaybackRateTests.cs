using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class PreviewPlaybackRateTests
{
    [Fact]
    public void PlaybackStartsAtNormalSpeed()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());

        Assert.Equal(PlaybackRates.Normal, preview.PlaybackRate);
        Assert.Equal("1×", preview.SelectedPlaybackRate.Label);
        Assert.Equal(PlaybackRates.Supported, preview.PlaybackRateOptions.Select(option => option.Rate));
        Assert.Equal(
            ["0.5×", "0.75×", "1×", "1.25×", "1.5×", "2×"],
            preview.PlaybackRateOptions.Select(option => option.Label));
    }

    [Fact]
    public void FasterAndSlowerMoveOneStepThroughTheOfferedSpeeds()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());

        preview.SpeedUp();
        Assert.Equal(1.25, preview.PlaybackRate);

        preview.SpeedUp();
        Assert.Equal(1.5, preview.PlaybackRate);

        preview.SpeedDown();
        Assert.Equal(1.25, preview.PlaybackRate);

        preview.SpeedDown();
        Assert.Equal(1.0, preview.PlaybackRate);
    }

    [Fact]
    public void TheFastestAndSlowestSpeedsStayPut()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());

        for (var step = 0; step < 10; step++)
        {
            preview.SpeedDown();
        }

        Assert.Equal(0.5, preview.PlaybackRate);
        Assert.Equal("0.5×", preview.SelectedPlaybackRate.Label);

        for (var step = 0; step < 10; step++)
        {
            preview.SpeedUp();
        }

        Assert.Equal(2.0, preview.PlaybackRate);
        Assert.Equal("2×", preview.SelectedPlaybackRate.Label);
    }

    [Fact]
    public void SelectingAnOptionChangesTheSpeedAndRaisesNotifications()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());
        var changed = new List<string?>();
        preview.PropertyChanged += (_, e) => changed.Add(e.PropertyName);

        preview.SelectedPlaybackRate = preview.PlaybackRateOptions.Single(option => option.Rate == 1.5);

        Assert.Equal(1.5, preview.PlaybackRate);
        Assert.Equal("1.5×", preview.SelectedPlaybackRate.Label);
        Assert.Contains(nameof(PreviewViewModel.SelectedPlaybackRate), changed);
        Assert.Contains(nameof(PreviewViewModel.PlaybackRate), changed);
    }

    [Fact]
    public void ClearingTheSelectionKeepsTheCurrentSpeed()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());
        preview.SelectedPlaybackRate = preview.PlaybackRateOptions.Single(option => option.Rate == 1.25);

        // A binding can push null while the view is being torn down; playback must not lose its speed.
        preview.SelectedPlaybackRate = null!;

        Assert.Equal(1.25, preview.PlaybackRate);
    }

    [Fact]
    public void AnUnknownOptionSnapsToTheNearestOfferedSpeed()
    {
        using var preview = new PreviewViewModel(new NullThumbnailService());

        preview.SelectedPlaybackRate = new PlaybackRateOption(1.7, "1.7×");

        Assert.Equal(1.5, preview.PlaybackRate);
        Assert.Same(preview.PlaybackRateOptions[4], preview.SelectedPlaybackRate);
    }

    [Fact]
    public void TheSavedSpeedIsRestored()
    {
        var settings = new FakeSettings();
        settings.Current.PlaybackRate = 1.5;

        using var preview = new PreviewViewModel(new NullThumbnailService(), settings: settings);

        Assert.Equal(1.5, preview.PlaybackRate);
        Assert.Equal("1.5×", preview.SelectedPlaybackRate.Label);
        Assert.Equal(0, settings.Saves);
    }

    [Fact]
    public void ASavedSpeedOutsideTheOfferedListIsNormalized()
    {
        var settings = new FakeSettings();
        settings.Current.PlaybackRate = 1.9;

        using var preview = new PreviewViewModel(new NullThumbnailService(), settings: settings);

        Assert.Equal(2.0, preview.PlaybackRate);
    }

    [Fact]
    public void ChoosingASpeedIsSaved()
    {
        var settings = new FakeSettings();
        using var preview = new PreviewViewModel(new NullThumbnailService(), settings: settings);

        preview.SpeedUp();

        Assert.Equal(1.25, settings.Current.PlaybackRate);
        Assert.Equal(1, settings.Saves);
    }

    [Fact]
    public void ShowingAnotherMediaKeepsTheChosenSpeed()
    {
        var settings = new FakeSettings();
        using var preview = new PreviewViewModel(new NullThumbnailService(), settings: settings);
        preview.SpeedUp();

        var library = new Library(@"C:\Frames\Test", "Test");
        preview.Show(library, TestRecords.Library("a.mp4", "a.mp4", kind: MediaKind.Video, id: 3));

        Assert.Equal(1.25, preview.PlaybackRate);
    }

    private sealed class FakeSettings : IAppSettingsService
    {
        public AppSettings Current { get; } = new();

        public int Saves { get; private set; }

        public void Load()
        {
        }

        public void Save() => Saves++;

        public void AddRecentLibrary(Library library)
        {
        }

        public void RemoveRecentLibrary(string rootPath)
        {
        }
    }
}