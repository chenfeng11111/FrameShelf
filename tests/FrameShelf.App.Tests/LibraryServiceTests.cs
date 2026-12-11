using System.IO;
using System.Text.Json;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class LibraryServiceTests
{
    private readonly LibraryService _service = new();

    [Fact]
    public async Task CreateWritesManifestAndHiddenDataDirectory()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("我的资源库");

        var library = await _service.CreateAsync(root, "  旅行收藏  ");

        Assert.Equal("旅行收藏", library.Name);
        Assert.True(_service.IsLibrary(root));
        Assert.True(Directory.Exists(library.DataDirectory));
        Assert.True(File.Exists(library.DatabasePath));

        var attributes = File.GetAttributes(library.DataDirectory);
        Assert.True(attributes.HasFlag(FileAttributes.Hidden));

        using var document = JsonDocument.Parse(await File.ReadAllTextAsync(library.ManifestPath));
        var manifest = document.RootElement;

        Assert.Equal(Library.CurrentFormatVersion, manifest.GetProperty("formatVersion").GetInt32());
        Assert.Equal("旅行收藏", manifest.GetProperty("name").GetString());
        Assert.True(manifest.TryGetProperty("createdAt", out _));
    }

    [Fact]
    public async Task CreateUsesFolderNameWhenNameIsBlank()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("照片库");

        var library = await _service.CreateAsync(root, "   ");

        Assert.Equal("照片库", library.Name);
    }

    [Fact]
    public async Task CreateRejectsFolderThatIsAlreadyALibrary()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("Library");

        await _service.CreateAsync(root, "第一个名字");

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _service.CreateAsync(root, "第二个名字"));

        Assert.Equal("该文件夹已经是资源库。", exception.Message);
    }

    [Fact]
    public async Task OpenReturnsManifestName()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("Library");

        await _service.CreateAsync(root, "原始名称");

        var library = await _service.OpenAsync(root);

        Assert.Equal("原始名称", library.Name);
        Assert.Equal(Path.GetFullPath(root), library.RootPath);
    }

    [Fact]
    public async Task OpenRejectsFolderWithoutManifest()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("Empty");
        Directory.CreateDirectory(root);

        var exception = await Assert.ThrowsAsync<DirectoryNotFoundException>(
            () => _service.OpenAsync(root));

        Assert.Equal("该文件夹不是资源库。", exception.Message);
        Assert.False(_service.IsLibrary(root));
    }

    [Fact]
    public async Task OpenRejectsCorruptManifest()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("Library");
        var library = await _service.CreateAsync(root, "库");

        await File.WriteAllTextAsync(library.ManifestPath, "{ this is not json");

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _service.OpenAsync(root));

        Assert.Equal("资源库标识文件已损坏。", exception.Message);
    }

    [Fact]
    public async Task OpenRejectsNewerFormatVersion()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("Library");
        var library = await _service.CreateAsync(root, "库");

        await RewriteManifestAsync(library, Library.CurrentFormatVersion + 1);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _service.OpenAsync(root));

        Assert.Equal("该资源库由更新版本的 FrameShelf 创建，无法打开。", exception.Message);
    }

    [Fact]
    public async Task OpenRejectsOlderFormatVersion()
    {
        using var workspace = new TempDirectory();
        var root = workspace.Combine("Library");
        var library = await _service.CreateAsync(root, "库");

        await RewriteManifestAsync(library, Library.CurrentFormatVersion - 1);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _service.OpenAsync(root));

        Assert.Equal("该资源库的格式版本不受支持。", exception.Message);
    }

    [Fact]
    public async Task OpenStoreInitializesDatabase()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        using var store = await _service.OpenStoreAsync(library);

        Assert.Same(library, store.Library);
        Assert.True(File.Exists(library.DatabasePath));
        Assert.Empty(await store.QueryMediaAsync(new MediaQuery()));
    }

    private static async Task RewriteManifestAsync(Library library, int formatVersion)
    {
        var manifest = new LibraryManifest
        {
            FormatVersion = formatVersion,
            Name = library.Name,
            CreatedAt = DateTimeOffset.UtcNow
        };

        await File.WriteAllTextAsync(
            library.ManifestPath,
            JsonSerializer.Serialize(manifest, new JsonSerializerOptions
            {
                PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
                WriteIndented = true
            }));
    }
}
