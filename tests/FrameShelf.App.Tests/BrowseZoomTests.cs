using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class BrowseZoomTests
{
    [Fact]
    public void ZoomRangesFromTwoToTenItemsPerRow()
    {
        Assert.Equal(2, BrowseZoom.MinItemsPerRow);
        Assert.Equal(10, BrowseZoom.MaxItemsPerRow);
        Assert.Equal(2, BrowseZoom.Clamp(1));
        Assert.Equal(10, BrowseZoom.Clamp(11));
        Assert.Equal(6, BrowseZoom.Clamp(6));
    }

    [Fact]
    public void TheZoomSliderReachesTwoItemsPerRow()
    {
        using var loader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(loader, new FakeSettings());

        Assert.Equal(BrowseZoom.MaxItemsPerRow - BrowseZoom.MinItemsPerRow, browse.ZoomSliderMaximum);

        browse.ZoomSliderValue = browse.ZoomSliderMaximum;

        Assert.Equal(BrowseZoom.MinItemsPerRow, browse.ItemsPerRow);
        Assert.Equal(browse.ZoomSliderMaximum, browse.ZoomSliderValue);

        browse.ZoomIn();

        // The largest zoom cannot go beyond two items per row.
        Assert.Equal(BrowseZoom.MinItemsPerRow, browse.ItemsPerRow);
    }

    private sealed class FakeSettings : IAppSettingsService
    {
        public AppSettings Current { get; } = new();

        public void Load()
        {
        }

        public void Save()
        {
        }

        public void AddRecentLibrary(Library library)
        {
        }

        public void RemoveRecentLibrary(string rootPath)
        {
        }
    }
}