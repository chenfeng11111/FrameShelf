using System.Windows.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class BrowseRenameKeyTests
{
    [Fact]
    public async Task F2AsksToRenameThePrimarySelection()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());

        browse.Attach(store, CancellationToken.None);
        await browse.ReloadAsync(preserveSelection: false);

        // Without a selection the key is left for the rest of the window.
        Assert.False(browse.HandleKey(Key.F2, control: false, shift: false));

        var selected = Assert.Single(browse.Items);
        browse.HandleItemClick(selected, control: false, shift: false);

        MediaItemViewModel? requested = null;
        browse.RenameRequested += (_, item) => requested = item;

        Assert.True(browse.HandleKey(Key.F2, control: false, shift: false));
        Assert.Same(selected, requested);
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