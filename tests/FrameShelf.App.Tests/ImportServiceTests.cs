using System.IO;
using System.Text;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class ImportServiceTests
{
    private readonly FolderScanner _scanner = new();
    private readonly ImportService _importService;

    public ImportServiceTests()
    {
        _importService = new ImportService(_scanner);
    }

    [Fact]
    public async Task CopyModePreservesFolderStructureAndTimestamps()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var timestamp = new DateTimeOffset(2024, 4, 5, 6, 7, 8, TimeSpan.Zero);
        var sourceFolder = workspace.Combine("来源");
        var firstSource = workspace.CreateFile(
            Path.Combine("来源", "旅行", "a.jpg"),
            "image-a",
            timestamp);
        var secondSource = workspace.CreateFile(
            Path.Combine("来源", "旅行", "sub", "b.mp4"),
            new byte[] { 1, 2, 3, 4, 5 },
            timestamp.AddDays(1));

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [sourceFolder],
            Mode = ImportMode.Copy,
            TargetFolder = "导入"
        });

        Assert.Equal(2, result.ImportedCount);
        Assert.Equal(0, result.SkippedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.Empty(result.Errors);

        var records = await store.QueryMediaAsync(new MediaQuery());
        Assert.Equal(2, records.Count);

        var first = records.Single(record => record.FileName == "a.jpg");
        Assert.Equal(MediaLocationKind.Library, first.LocationKind);
        Assert.Equal(Path.Combine("导入", "来源", "旅行", "a.jpg"), first.StoredPath);
        Assert.Equal(Path.Combine("导入", "来源", "旅行"), first.Folder);

        var second = records.Single(record => record.FileName == "b.mp4");
        Assert.Equal(Path.Combine("导入", "来源", "旅行", "sub", "b.mp4"), second.StoredPath);
        Assert.Equal(Path.Combine("导入", "来源", "旅行", "sub"), second.Folder);
        Assert.Equal(MediaKind.Video, second.Kind);

        var firstTarget = first.ResolvePath(library.RootPath);
        var secondTarget = second.ResolvePath(library.RootPath);

        Assert.True(File.Exists(firstTarget));
        Assert.True(File.Exists(secondTarget));
        Assert.Equal("image-a", await File.ReadAllTextAsync(firstTarget));
        Assert.Equal(new byte[] { 1, 2, 3, 4, 5 }, await File.ReadAllBytesAsync(secondTarget));

        Assert.Equal(
            TruncateToSecond(timestamp.UtcDateTime),
            TruncateToSecond(File.GetLastWriteTimeUtc(firstTarget)));
        Assert.Equal(
            TruncateToSecond(timestamp.AddDays(1).UtcDateTime),
            TruncateToSecond(File.GetLastWriteTimeUtc(secondTarget)));

        Assert.Equal(firstSource, Path.Combine(workspace.Path, "来源", "旅行", "a.jpg"));
        Assert.Equal(secondSource, Path.Combine(workspace.Path, "来源", "旅行", "sub", "b.mp4"));
    }

    [Fact]
    public async Task ReferenceModeCopiesNothingAndStoresAbsolutePaths()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(
            Path.Combine("外部", "ref.jpg"),
            "referenced",
            new DateTimeOffset(2024, 1, 2, 3, 4, 5, TimeSpan.Zero));

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [source],
            Mode = ImportMode.Reference
        });

        Assert.Equal(1, result.ImportedCount);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(MediaLocationKind.Referenced, record.LocationKind);
        Assert.Equal(Path.GetFullPath(source), record.StoredPath);
        Assert.Equal(Path.GetDirectoryName(Path.GetFullPath(source)), record.Folder);
        Assert.Equal(Path.GetFullPath(source), record.ResolvePath(library.RootPath));

        Assert.False(File.Exists(Path.Combine(library.RootPath, "ref.jpg")));
        Assert.Empty(MediaFiles(library));
    }

    [Theory]
    [InlineData(ImportMode.Copy)]
    [InlineData(ImportMode.Reference)]
    [InlineData(ImportMode.Move)]
    public async Task SourceInsideLibraryIsRegisteredWithoutCopying(ImportMode mode)
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(
            Path.Combine("Library", "子目录", "inside.jpg"),
            "inside",
            new DateTimeOffset(2024, 2, 3, 4, 5, 6, TimeSpan.Zero));

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [source],
            Mode = mode,
            TargetFolder = "导入"
        });

        Assert.Equal(1, result.ImportedCount);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(MediaLocationKind.Library, record.LocationKind);
        Assert.Equal(Path.Combine("子目录", "inside.jpg"), record.StoredPath);
        Assert.Equal(Path.Combine("子目录"), record.Folder);
        Assert.True(File.Exists(source));
        Assert.Single(MediaFiles(library));
    }

    [Fact]
    public async Task IdenticalExistingTargetIsRegisteredWithoutCopying()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var timestamp = new DateTimeOffset(2024, 3, 4, 5, 6, 7, TimeSpan.Zero);
        var source = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "same-content", timestamp);
        var existingTarget = workspace.CreateFile(Path.Combine("Library", "a.jpg"), "same-content", timestamp);

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [source],
            Mode = ImportMode.Copy
        });

        Assert.Equal(1, result.ImportedCount);
        Assert.Equal(0, result.SkippedCount);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("a.jpg", record.StoredPath);
        Assert.True(File.Exists(existingTarget));
        Assert.Single(MediaFiles(library));
    }

    [Fact]
    public async Task DifferentExistingTargetIsRenamed()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var oldTimestamp = new DateTimeOffset(2020, 1, 1, 0, 0, 0, TimeSpan.Zero);
        var source = workspace.CreateFile(
            Path.Combine("来源", "a.jpg"),
            "new-content",
            new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero));
        var existing = workspace.CreateFile(Path.Combine("Library", "a.jpg"), "old-content", oldTimestamp);

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [source],
            Mode = ImportMode.Copy
        });

        Assert.Equal(1, result.ImportedCount);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("a (1).jpg", record.StoredPath);

        var renamed = Path.Combine(library.RootPath, "a (1).jpg");
        Assert.True(File.Exists(renamed));
        Assert.Equal("new-content", await File.ReadAllTextAsync(renamed));
        Assert.Equal("old-content", await File.ReadAllTextAsync(existing));
        Assert.Equal(2, MediaFiles(library).Count());
    }

    [Fact]
    public async Task ImportingTheSameSourceTwiceSkipsTheSecondImport()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(
            Path.Combine("来源", "a.jpg"),
            "content",
            new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero));

        var request = new ImportRequest
        {
            SourcePaths = [source],
            Mode = ImportMode.Copy
        };

        var first = await _importService.ImportAsync(library, store, request);
        var second = await _importService.ImportAsync(library, store, request);

        Assert.Equal(1, first.ImportedCount);
        Assert.Equal(0, second.ImportedCount);
        Assert.Equal(1, second.SkippedCount);
        Assert.Equal(0, second.FailedCount);
        Assert.Single(await store.QueryMediaAsync(new MediaQuery()));
        Assert.Single(MediaFiles(library));
    }

    [Fact]
    public async Task UnsupportedFilesAndDataDirectoryContentAreIgnored()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var sourceFolder = workspace.Combine("来源");
        workspace.CreateFile(Path.Combine("来源", "picture.jpg"), "picture");
        workspace.CreateFile(Path.Combine("来源", "notes.txt"), "notes");
        workspace.CreateFile(Path.Combine("来源", ".frameshelf", "hidden.jpg"), "hidden");

        var candidates = await _importService.EnumerateCandidatesAsync([sourceFolder]);

        Assert.Equal(["picture.jpg"], candidates.Select(item => item.FileName));

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [sourceFolder],
            Mode = ImportMode.Copy
        });

        Assert.Equal(1, result.ImportedCount);
        Assert.Single(await store.QueryMediaAsync(new MediaQuery()));
        Assert.DoesNotContain(MediaFiles(library), path => path.Contains(Library.DataDirectoryName, StringComparison.OrdinalIgnoreCase));
    }

    [Fact]
    public async Task EnumerateCandidatesKeepsSourceOrderDeduplicatesAndSkipsMissingPaths()
    {
        using var workspace = new TempDirectory();
        workspace.CreateFile(Path.Combine("集合一", "b.jpg"), "b");
        workspace.CreateFile(Path.Combine("集合一", "a.jpg"), "a");
        var nested = workspace.CreateFile(Path.Combine("集合一", "子", "c.png"), "c");
        workspace.CreateFile(Path.Combine("集合一", "skip.txt"), "skip");

        var candidates = await _importService.EnumerateCandidatesAsync(
        [
            workspace.Combine("集合一"),
            nested,
            workspace.Combine("不存在"),
            Path.Combine(workspace.Path, "集合一", "skip.txt")
        ]);

        Assert.Equal(["a.jpg", "b.jpg", "c.png"], candidates.Select(item => item.FileName));
    }

    [Fact]
    public async Task PreCancelledTokenThrows()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);
        var source = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "a");

        using var cancellation = new CancellationTokenSource();
        await cancellation.CancelAsync();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
            _importService.ImportAsync(
                library,
                store,
                new ImportRequest { SourcePaths = [source], Mode = ImportMode.Copy },
                cancellationToken: cancellation.Token));
    }

    [Fact]
    public async Task ProgressIsReportedForEveryFile()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("来源", "a.jpg"), Encoding.UTF8.GetBytes("12345"));
        workspace.CreateFile(Path.Combine("来源", "b.jpg"), Encoding.UTF8.GetBytes("1234567890"));

        var progress = new InlineProgress<ImportProgress>();

        var result = await _importService.ImportAsync(
            library,
            store,
            new ImportRequest
            {
                SourcePaths = [workspace.Combine("来源")],
                Mode = ImportMode.Copy
            },
            progress);

        Assert.Equal(2, result.ImportedCount);
        Assert.Equal(2, progress.Values.Count);

        var last = progress.Values[^1];
        Assert.Equal(2, last.ProcessedFiles);
        Assert.Equal(2, last.TotalFiles);
        Assert.Equal(15, last.TotalBytes);
        Assert.Equal(15, last.CopiedBytes);
        Assert.Equal(1, progress.Values[0].ProcessedFiles);
        Assert.False(string.IsNullOrEmpty(last.CurrentFile));
    }

    [Fact]
    public async Task ReferenceModeReportsZeroTotalBytes()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);
        var source = workspace.CreateFile(Path.Combine("外部", "a.jpg"), "abc");

        var progress = new InlineProgress<ImportProgress>();

        await _importService.ImportAsync(
            library,
            store,
            new ImportRequest { SourcePaths = [source], Mode = ImportMode.Reference },
            progress);

        var last = progress.Values[^1];
        Assert.Equal(0, last.TotalBytes);
        Assert.Equal(0, last.CopiedBytes);
        Assert.Equal(1, last.TotalFiles);
    }

    [Fact]
    public async Task MoveModeMovesFilesAndRemovesTheEmptySourceFolder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var timestamp = new DateTimeOffset(2024, 4, 5, 6, 7, 8, TimeSpan.Zero);
        var sourceFolder = workspace.Combine("来源");
        var firstSource = workspace.CreateFile(Path.Combine("来源", "旅行", "a.jpg"), "image-a", timestamp);
        var secondSource = workspace.CreateFile(
            Path.Combine("来源", "旅行", "sub", "b.mp4"),
            new byte[] { 1, 2, 3, 4, 5 },
            timestamp.AddDays(1));

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [sourceFolder],
            Mode = ImportMode.Move,
            TargetFolder = "导入"
        });

        Assert.Equal(2, result.ImportedCount);
        Assert.Equal(0, result.SkippedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.Empty(result.Errors);

        Assert.False(File.Exists(firstSource));
        Assert.False(File.Exists(secondSource));
        Assert.False(Directory.Exists(sourceFolder));

        var records = await store.QueryMediaAsync(new MediaQuery());
        var first = records.Single(record => record.FileName == "a.jpg");
        var second = records.Single(record => record.FileName == "b.mp4");

        Assert.Equal(Path.Combine("导入", "来源", "旅行", "a.jpg"), first.StoredPath);
        Assert.Equal(Path.Combine("导入", "来源", "旅行", "sub", "b.mp4"), second.StoredPath);
        Assert.Equal("image-a", await File.ReadAllTextAsync(first.ResolvePath(library.RootPath)));
        Assert.Equal(new byte[] { 1, 2, 3, 4, 5 }, await File.ReadAllBytesAsync(second.ResolvePath(library.RootPath)));
        Assert.Equal(
            TruncateToSecond(timestamp.UtcDateTime),
            TruncateToSecond(File.GetLastWriteTimeUtc(first.ResolvePath(library.RootPath))));
    }

    [Fact]
    public async Task MoveModeKeepsSourceFoldersThatStillHoldOtherFiles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var sourceFolder = workspace.Combine("来源");
        var source = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "image");
        var other = workspace.CreateFile(Path.Combine("来源", "notes.txt"), "notes");

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [sourceFolder],
            Mode = ImportMode.Move
        });

        Assert.Equal(1, result.ImportedCount);
        Assert.False(File.Exists(source));
        Assert.True(File.Exists(other));
        Assert.True(Directory.Exists(sourceFolder));
        Assert.Single(MediaFiles(library));
    }

    [Fact]
    public async Task MoveModeKeepsTheOriginalWhenAnIdenticalFileExists()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var timestamp = new DateTimeOffset(2024, 3, 4, 5, 6, 7, TimeSpan.Zero);
        var source = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "same-content", timestamp);
        workspace.CreateFile(Path.Combine("Library", "a.jpg"), "same-content", timestamp);

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [source],
            Mode = ImportMode.Move
        });

        Assert.Equal(1, result.ImportedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.True(File.Exists(source));
        Assert.Single(MediaFiles(library));

        var note = Assert.Single(result.Errors);
        Assert.Contains("原文件保留在原位置", note);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("a.jpg", record.StoredPath);
    }

    [Fact]
    public async Task MoveModeRenamesWhenTheTargetNameIsTaken()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(
            Path.Combine("来源", "a.jpg"),
            "new-content",
            new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero));
        workspace.CreateFile(
            Path.Combine("Library", "a.jpg"),
            "old-content",
            new DateTimeOffset(2020, 1, 1, 0, 0, 0, TimeSpan.Zero));

        var result = await _importService.ImportAsync(library, store, new ImportRequest
        {
            SourcePaths = [source],
            Mode = ImportMode.Move
        });

        Assert.Equal(1, result.ImportedCount);
        Assert.False(File.Exists(source));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("a (1).jpg", record.StoredPath);
        Assert.Equal("new-content", await File.ReadAllTextAsync(Path.Combine(library.RootPath, "a (1).jpg")));
        Assert.Equal("old-content", await File.ReadAllTextAsync(Path.Combine(library.RootPath, "a.jpg")));
    }

    [Fact]
    public async Task MoveModeReportsAFileThatCannotBeMoved()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "locked");

        await using (var handle = new FileStream(source, FileMode.Open, FileAccess.Read, FileShare.Read))
        {
            var result = await _importService.ImportAsync(library, store, new ImportRequest
            {
                SourcePaths = [source],
                Mode = ImportMode.Move
            });

            Assert.Equal(0, result.ImportedCount);
            Assert.Equal(1, result.FailedCount);
            Assert.Single(result.Errors);
            Assert.True(File.Exists(source));
            Assert.Empty(MediaFiles(library));
        }
    }

    private static DateTime TruncateToSecond(DateTime value) =>
        new(value.Ticks - (value.Ticks % TimeSpan.TicksPerSecond), value.Kind);

    private static IEnumerable<string> MediaFiles(Library library) =>
        Directory
            .EnumerateFiles(library.RootPath, "*", SearchOption.AllDirectories)
            .Where(path => !path.Split(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar)
                .Any(segment => string.Equals(segment, Library.DataDirectoryName, StringComparison.OrdinalIgnoreCase)));
}
