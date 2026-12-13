using System.IO;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

/// <summary>
/// 从应用外部拖入的文件会打开导入弹窗，其路径已预先填入来源列表。浏览区决定
/// 拖放内容中哪些路径可以导入并上报它们，因此这些测试覆盖载荷规则
/// 以及弹窗提供的目标文件夹。
/// </summary>
public sealed class BrowseDropTests : IDisposable
{
    private readonly ThumbnailLoader _loader = new(new NullThumbnailService());
    private readonly BrowseViewModel _browse;

    public BrowseDropTests() => _browse = new BrowseViewModel(_loader, new FakeSettings());

    public void Dispose() => _loader.Dispose();

    [Fact]
    public void OnlySupportedFilesAndFoldersAreAccepted()
    {
        using var workspace = new TempDirectory();

        var image = workspace.CreateFile("a.jpg", "image");
        var video = workspace.CreateFile(Path.Combine("clips", "b.mp4"), "video");
        var text = workspace.CreateFile("notes.txt", "text");
        var folder = workspace.Combine("相册");
        Directory.CreateDirectory(folder);

        var accepted = BrowseDropRules.AcceptedPaths(
            [image, video, text, folder, workspace.Combine("missing.jpg")]);

        // 文件夹总是被接受：导入器会遍历它，因此即使文件夹本身不是媒体文件，
        // 其中的媒体也能被找到。
        Assert.Equal([image, video, folder], accepted);
    }

    [Fact]
    public void DuplicatesAndBlankEntriesAreIgnored()
    {
        using var workspace = new TempDirectory();
        var image = workspace.CreateFile("a.jpg", "image");

        var accepted = BrowseDropRules.AcceptedPaths(
            [image, image.ToUpperInvariant(), $" {image} ", string.Empty, "   ", null]);

        Assert.Equal([image], accepted);
    }

    [Fact]
    public void DroppingFilesWithoutALibraryOpenIsIgnored()
    {
        using var workspace = new TempDirectory();
        var image = workspace.CreateFile("a.jpg", "image");

        var imported = new List<IReadOnlyList<string>>();
        _browse.ImportRequested += (_, paths) => imported.Add(paths);

        Assert.False(_browse.HandleDrop([image]));
        Assert.Empty(imported);
    }

    [Fact]
    public async Task DroppingSupportedFilesReportsThemForImport()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image");
        var text = workspace.CreateFile("b.txt", "text");

        _browse.Attach(store, CancellationToken.None);

        var imported = new List<IReadOnlyList<string>>();
        _browse.ImportRequested += (_, paths) => imported.Add(paths);

        Assert.True(_browse.HandleDrop([image, text]));
        Assert.Equal([image], Assert.Single(imported));

        // 载荷中没有任何媒体文件时不会被接受，因此不会导入任何内容。
        Assert.False(_browse.HandleDrop([text]));
        Assert.Single(imported);
    }

    [Fact]
    public async Task TheDropHintNamesTheDefaultTargetFolder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var folder = Path.Combine("旅行", "2024");

        _browse.Attach(store, CancellationToken.None);

        var changed = new List<string?>();
        _browse.PropertyChanged += (_, e) => changed.Add(e.PropertyName);

        Assert.Equal("默认目标文件夹：资源库根目录", _browse.DropTargetLabel);

        _browse.SetFolderFilter(MediaLocationKind.Library, folder);

        Assert.Equal($"默认目标文件夹：{folder}", _browse.DropTargetLabel);
        Assert.Contains(nameof(BrowseViewModel.DropTargetLabel), changed);

        // 外部引用的文件夹不是导入目标：弹窗改为提供资源库根目录。
        _browse.SetFolderFilter(MediaLocationKind.Referenced, @"D:\外部素材");

        Assert.Equal("默认目标文件夹：资源库根目录", _browse.DropTargetLabel);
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
