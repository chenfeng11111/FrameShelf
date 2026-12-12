using System.IO;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

/// <summary>
/// Files dragged in from outside the application open the import dialog with their paths already in
/// the source list. The browser decides which paths of the drop can be imported at all and reports
/// them, so these tests cover the payload rules and the folder the dialog offers as the target.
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

        // A folder is always accepted: the importer walks it, so its media are found even though the
        // folder itself is not a media file.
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

        // A payload without a single media file is not taken, so nothing is imported.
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

        // Referenced folders are not import targets: the dialog offers the library root instead.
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
