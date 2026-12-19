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

        // 没有选中项时，该按键留给窗口的其他部分处理。
        Assert.False(browse.HandleKey(Key.F2, control: false, shift: false));

        var raised = 0;
        browse.RenameRequested += (_, _) => raised++;

        // 单个文件和多个文件都会请求主视图模型重命名选中项；由选中文件的数量
        // 决定走单个流程还是批量流程。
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
