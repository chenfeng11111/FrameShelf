using System.Windows.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

public sealed class BrowseRenameKeyTests
{
    [Fact]
    public async Task F2AsksToRenameTheSelection()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.jpg", "b.jpg")
        ]);

        using var thumbnailLoader = new ThumbnailLoader(new NullThumbnailService());
        var browse = new BrowseViewModel(thumbnailLoader, new FakeSettings());

        browse.Attach(store, CancellationToken.None);
        await browse.ReloadAsync(preserveSelection: false);

        // Without a selection the key is left for the rest of the window.
        Assert.False(browse.HandleKey(Key.F2, control: false, shift: false));

        var raised = 0;
        browse.RenameRequested += (_, _) => raised++;

        // One file and several files both ask the main view model to rename the selection; it is
        // the number of selected files that decides between the single and the batch flow.
        browse.HandleItemClick(browse.Items[0], control: false, shift: false);
        Assert.True(browse.HandleKey(Key.F2, control: false, shift: false));

        browse.HandleItemClick(browse.Items[1], control: true, shift: false);
        Assert.Equal(2, browse.SelectedItems.Count);
        Assert.True(browse.HandleKey(Key.F2, control: false, shift: false));

        Assert.Equal(2, raised);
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
