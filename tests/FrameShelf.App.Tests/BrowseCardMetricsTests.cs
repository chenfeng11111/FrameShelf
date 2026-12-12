using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

/// <summary>
/// Card sizes are derived from the width of the browser and the number of items per row.
/// A row of cards has to fit that width exactly: no clipping on the right, no gap either.
/// </summary>
public sealed class BrowseCardMetricsTests : IDisposable
{
    private const double CardGap = 12;
    private const double TextAreaHeight = 52;

    private readonly ThumbnailLoader _loader = new(new NullThumbnailService());
    private readonly BrowseViewModel _browse;

    public BrowseCardMetricsTests() => _browse = new BrowseViewModel(_loader, new FakeSettings());

    public void Dispose() => _loader.Dispose();

    [Theory]
    [InlineData(2)]
    [InlineData(3)]
    [InlineData(5)]
    [InlineData(10)]
    public void ARowOfCardsFillsTheViewportWithoutOverflowingIt(int itemsPerRow)
    {
        SetItemsPerRow(itemsPerRow);

        const double viewport = 1225;
        _browse.UpdateViewportWidth(viewport);

        // Every card has a right margin, the last one included, so the row is
        // ItemsPerRow * (CardWidth + CardGap) wide.
        var rowWidth = itemsPerRow * (_browse.CardWidth + CardGap);

        Assert.True(rowWidth <= viewport, $"每行 {itemsPerRow} 个时整行 {rowWidth} 超过视口 {viewport}");
        Assert.True(rowWidth > viewport - itemsPerRow, $"每行 {itemsPerRow} 个时整行 {rowWidth} 没有铺满视口 {viewport}");
    }

    [Fact]
    public void TheLargestZoomGrowsPastTheThumbnailPixelSize()
    {
        SetItemsPerRow(BrowseZoom.MinItemsPerRow);
        _browse.UpdateViewportWidth(1225);

        Assert.Equal(600d, _browse.CardWidth);
        Assert.Equal(Math.Round(_browse.CardWidth * 9 / 16), _browse.ThumbnailHeight);
        Assert.Equal(_browse.ThumbnailHeight + TextAreaHeight, _browse.CardHeight);
    }

    [Fact]
    public void CardsDoNotShrinkBelowTheMinimumWidth()
    {
        SetItemsPerRow(BrowseZoom.MaxItemsPerRow);
        _browse.UpdateViewportWidth(200);

        Assert.Equal(72d, _browse.CardWidth);
    }

    private void SetItemsPerRow(int itemsPerRow)
    {
        _browse.ZoomSliderValue = BrowseZoom.MaxItemsPerRow - itemsPerRow;
        Assert.Equal(itemsPerRow, _browse.ItemsPerRow);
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
