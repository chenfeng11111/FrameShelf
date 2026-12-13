using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class LibraryOrganizerTests
{
    private readonly LibraryOrganizer _organizer = new();

    /// <summary>一个永久删除文件和文件夹，并记录所请求删除路径的整理器。</summary>
    private static (LibraryOrganizer Organizer, List<string> DeletedFiles, List<string> DeletedFolders) CreateRecordingOrganizer()
    {
        var deletedFiles = new List<string>();
        var deletedFolders = new List<string>();

        var organizer = new LibraryOrganizer(
            path =>
            {
                deletedFiles.Add(path);
                File.Delete(path);
            },
            path =>
            {
                deletedFolders.Add(path);
                Directory.Delete(path, recursive: true);
            });

        return (organizer, deletedFiles, deletedFolders);
    }

    [Fact]
    public async Task GetFoldersListsNestedAndEmptyFoldersButNotTheDataDirectory()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        Directory.CreateDirectory(Path.Combine(library.RootPath, "旅行", "2024"));
        Directory.CreateDirectory(Path.Combine(library.RootPath, "空文件夹"));
        Directory.CreateDirectory(Path.Combine(library.DataDirectory, "thumbnails"));

        var folders = _organizer.GetFolders(library);

        Assert.Equal(
            new[] { Path.Combine("旅行", "2024"), "旅行", "空文件夹" }
                .OrderBy(folder => folder, StringComparer.OrdinalIgnoreCase),
            folders);
    }

    [Fact]
    public async Task CreateFolderAtRootAndBelowAnotherFolder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        var root = await _organizer.CreateFolderAsync(library, null, "  旅行  ");
        var nested = await _organizer.CreateFolderAsync(library, root, "2024");

        Assert.Equal("旅行", root);
        Assert.Equal(Path.Combine("旅行", "2024"), nested);
        Assert.True(Directory.Exists(Path.Combine(library.RootPath, "旅行", "2024")));
        Assert.Contains(nested, _organizer.GetFolders(library));
    }

    [Fact]
    public async Task CreateFolderRejectsDuplicates()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        await _organizer.CreateFolderAsync(library, null, "旅行");

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _organizer.CreateFolderAsync(library, null, "旅行"));

        Assert.Equal("文件夹“旅行”已存在。", exception.Message);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("a\\b")]
    [InlineData("a/b")]
    [InlineData("a:b")]
    [InlineData("..")]
    [InlineData(".")]
    [InlineData("末尾.")]
    public async Task CreateFolderRejectsInvalidNames(string name)
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        await Assert.ThrowsAnyAsync<Exception>(
            () => _organizer.CreateFolderAsync(library, null, name));

        Assert.Empty(_organizer.GetFolders(library));
    }

    [Fact]
    public async Task CreateFolderRejectsParentsOutsideTheLibrary()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        await Assert.ThrowsAsync<ArgumentException>(
            () => _organizer.CreateFolderAsync(library, "..", "外部"));
        await Assert.ThrowsAsync<ArgumentException>(
            () => _organizer.CreateFolderAsync(library, Library.DataDirectoryName, "内部"));
    }

    [Fact]
    public async Task MoveMovesTheFileAndUpdatesTheRecord()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync([TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg")]);
        Directory.CreateDirectory(Path.Combine(library.RootPath, "旅行"));

        var result = await _organizer.MoveMediaAsync(library, store, inserted, "旅行");

        Assert.Equal(1, result.MovedCount);
        Assert.Equal(0, result.SkippedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.Empty(result.Errors);

        Assert.False(File.Exists(source));
        Assert.Equal("content", await File.ReadAllTextAsync(Path.Combine(library.RootPath, "旅行", "a.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(Path.Combine("旅行", "a.jpg"), record.StoredPath);
        Assert.Equal("旅行", record.Folder);
        Assert.Equal(record.Id, inserted[0].Id);
    }

    [Fact]
    public async Task MoveToRootUsesTheLibraryRoot()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync([TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg")]);

        var result = await _organizer.MoveMediaAsync(library, store, inserted, null);

        Assert.Equal(1, result.MovedCount);
        Assert.True(File.Exists(Path.Combine(library.RootPath, "a.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("a.jpg", record.StoredPath);
        Assert.Equal(string.Empty, record.Folder);
    }

    [Fact]
    public async Task MoveRenamesWhenTheTargetNameIsTaken()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "moving");
        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "existing");
        var inserted = await store.AddMediaAsync([TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg")]);

        var result = await _organizer.MoveMediaAsync(library, store, inserted, "旅行");

        Assert.Equal(1, result.MovedCount);
        Assert.Equal("existing", await File.ReadAllTextAsync(Path.Combine(library.RootPath, "旅行", "a.jpg")));
        Assert.Equal("moving", await File.ReadAllTextAsync(Path.Combine(library.RootPath, "旅行", "a (1).jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(Path.Combine("旅行", "a (1).jpg"), record.StoredPath);
    }

    [Fact]
    public async Task MoveSkipsReferencedFilesAndFilesAlreadyInTheTarget()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");
        workspace.CreateFile(Path.Combine("Library", "旅行", "b.jpg"), "already there");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Referenced(referencedPath),
            TestRecords.Library(Path.Combine("旅行", "b.jpg"), "b.jpg")
        ]);

        var result = await _organizer.MoveMediaAsync(library, store, inserted, "旅行");

        Assert.Equal(0, result.MovedCount);
        Assert.Equal(2, result.SkippedCount);
        Assert.True(File.Exists(referencedPath));

        var records = await store.QueryMediaAsync(new MediaQuery());
        Assert.Equal(referencedPath, records.Single(record => record.LocationKind == MediaLocationKind.Referenced).StoredPath);
        Assert.Equal(Path.Combine("旅行", "b.jpg"), records.Single(record => record.LocationKind == MediaLocationKind.Library).StoredPath);
    }

    [Fact]
    public async Task MoveReportsMissingFiles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync([TestRecords.Library(Path.Combine("照片", "gone.jpg"), "gone.jpg")]);

        var result = await _organizer.MoveMediaAsync(library, store, inserted, null);

        Assert.Equal(0, result.MovedCount);
        Assert.Equal(1, result.FailedCount);
        Assert.Equal("gone.jpg：文件不存在。", Assert.Single(result.Errors));
    }

    [Fact]
    public async Task MoveRollsTheFileBackWhenTheRecordCannotBeUpdated()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // 第二条记录已经占用了目标路径，因此第一条记录的数据库更新会失败。
        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "moving");
        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Library("a.jpg", "a.jpg")
        ]);

        var result = await _organizer.MoveMediaAsync(library, store, [inserted[0]], null);

        Assert.Equal(0, result.MovedCount);
        Assert.Equal(1, result.FailedCount);
        Assert.Single(result.Errors);
        Assert.True(File.Exists(Path.Combine(library.RootPath, "照片", "a.jpg")));
        Assert.False(File.Exists(Path.Combine(library.RootPath, "a.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library,
            Folder = "照片"
        })).Single();
        Assert.Equal(Path.Combine("照片", "a.jpg"), record.StoredPath);
    }

    [Fact]
    public async Task MoveRejectsTargetsOutsideTheLibraryOrMissingFolders()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        await Assert.ThrowsAsync<ArgumentException>(
            () => _organizer.MoveMediaAsync(library, store, inserted, ".."));
        await Assert.ThrowsAsync<ArgumentException>(
            () => _organizer.MoveMediaAsync(library, store, inserted, Library.DataDirectoryName));
        await Assert.ThrowsAsync<DirectoryNotFoundException>(
            () => _organizer.MoveMediaAsync(library, store, inserted, "不存在的文件夹"));
    }

    [Fact]
    public async Task MoveCountsEveryRecordSeparately()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "照片", "b.jpg"), "b");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("照片", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("照片", "gone.jpg"), "gone.jpg")
        ]);

        var result = await _organizer.MoveMediaAsync(library, store, inserted, null);

        Assert.Equal(2, result.MovedCount);
        Assert.Equal(1, result.FailedCount);
        Assert.Equal(0, result.SkippedCount);
        Assert.Equal(
            2,
            (await store.QueryMediaAsync(new MediaQuery
            {
                LocationKind = MediaLocationKind.Library,
                Folder = string.Empty,
                IncludeSubfolders = false
            })).Count);
        Assert.Single(await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library,
            Folder = "照片"
        }));
    }

    [Fact]
    public async Task MoveReportsProgressForEveryFileIncludingSkippedOnes()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");
        Directory.CreateDirectory(Path.Combine(library.RootPath, "旅行"));

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Referenced(referencedPath)
        ]);

        var progress = new InlineProgress<MediaOperationProgress>();

        await _organizer.MoveMediaAsync(library, store, inserted, "旅行", progress);

        // 外部引用的文件会被跳过，但仍计为已处理：这个数字表示列表中有多少
        // 已完成操作，而不是有多少被移动。
        Assert.Equal(
            [
                new MediaOperationProgress(2, 0),
                new MediaOperationProgress(2, 1),
                new MediaOperationProgress(2, 2)
            ],
            progress.Values);
    }

    [Fact]
    public async Task RenameRenamesTheFileAndUpdatesTheRecord()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync([TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg")]);

        var renamedPath = await _organizer.RenameMediaAsync(library, store, inserted[0], "  新名字  ");

        Assert.Equal(Path.Combine("照片", "新名字.jpg"), renamedPath);
        Assert.False(File.Exists(source));
        Assert.Equal(
            "content",
            await File.ReadAllTextAsync(Path.Combine(library.RootPath, "照片", "新名字.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(inserted[0].Id, record.Id);
        Assert.Equal(Path.Combine("照片", "新名字.jpg"), record.StoredPath);
        Assert.Equal("照片", record.Folder);
        Assert.Equal("新名字.jpg", record.FileName);
    }

    [Fact]
    public async Task RenameKeepsTheExtensionWhenTheNameContainsDots()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "photo.2024.jpg"), "content");
        var inserted = await store.AddMediaAsync(
            [TestRecords.Library(Path.Combine("旅行", "photo.2024.jpg"), "photo.2024.jpg")]);

        var renamedPath = await _organizer.RenameMediaAsync(library, store, inserted[0], "summer");

        Assert.Equal(Path.Combine("旅行", "summer.jpg"), renamedPath);
        Assert.True(File.Exists(Path.Combine(library.RootPath, "旅行", "summer.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("summer.jpg", record.FileName);
    }

    [Fact]
    public async Task RenameCanChangeOnlyTheCase()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        var renamedPath = await _organizer.RenameMediaAsync(library, store, inserted[0], "A");

        Assert.Equal("A.jpg", renamedPath);
        Assert.True(File.Exists(Path.Combine(library.RootPath, "A.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("A.jpg", record.FileName);
    }

    [Fact]
    public async Task RenameWithTheSameNameChangesNothing()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(Path.Combine("Library", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        var renamedPath = await _organizer.RenameMediaAsync(library, store, inserted[0], "a");

        Assert.Equal("a.jpg", renamedPath);
        Assert.True(File.Exists(source));
    }

    [Fact]
    public async Task RenameRejectsReferencedFiles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");
        var inserted = await store.AddMediaAsync([TestRecords.Referenced(referencedPath)]);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _organizer.RenameMediaAsync(library, store, inserted[0], "renamed"));

        Assert.Contains("外部引用", exception.Message, StringComparison.Ordinal);
        Assert.True(File.Exists(referencedPath));
    }

    [Fact]
    public async Task RenameRejectsAnExistingTarget()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(Path.Combine("Library", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "b.jpg"), "b");
        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _organizer.RenameMediaAsync(library, store, inserted[0], "b"));

        Assert.Equal("文件“b.jpg”已存在。", exception.Message);
        Assert.True(File.Exists(source));
        Assert.Equal("b", await File.ReadAllTextAsync(Path.Combine(library.RootPath, "b.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal("a.jpg", record.FileName);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("a\\b")]
    [InlineData("a/b")]
    [InlineData("a:b")]
    [InlineData("a?b")]
    [InlineData("..")]
    [InlineData(".")]
    [InlineData("末尾.")]
    [InlineData("CON")]
    [InlineData("nul")]
    public async Task RenameRejectsInvalidNames(string name)
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var source = workspace.CreateFile(Path.Combine("Library", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        await Assert.ThrowsAnyAsync<Exception>(
            () => _organizer.RenameMediaAsync(library, store, inserted[0], name));

        Assert.True(File.Exists(source));
        Assert.Equal("a.jpg", (await store.QueryMediaAsync(new MediaQuery())).Single().FileName);
    }

    [Fact]
    public async Task RenameReportsMissingFiles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync([TestRecords.Library("gone.jpg", "gone.jpg")]);

        var exception = await Assert.ThrowsAsync<FileNotFoundException>(
            () => _organizer.RenameMediaAsync(library, store, inserted[0], "renamed"));

        Assert.Contains("gone.jpg", exception.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task RenameRollsTheFileBackWhenTheRecordCannotBeUpdated()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // 第二条记录已经占用了目标路径，因此第一条记录的数据库更新会失败。
        var source = workspace.CreateFile(Path.Combine("Library", "a.jpg"), "moving");
        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.jpg", "b.jpg")
        ]);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _organizer.RenameMediaAsync(library, store, inserted[0], "b"));

        Assert.Contains("记录更新失败", exception.Message, StringComparison.Ordinal);
        Assert.True(File.Exists(source));
        Assert.False(File.Exists(Path.Combine(library.RootPath, "b.jpg")));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single(item => item.Id == inserted[0].Id);
        Assert.Equal("a.jpg", record.FileName);
        Assert.Equal("a.jpg", record.StoredPath);
    }

    [Fact]
    public async Task RenameFolderRenamesTheFolderAndUpdatesTheRecordsInsideIt()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "旅行", "2024", "b.jpg"), "b");
        workspace.CreateFile(Path.Combine("Library", "旅行2", "c.jpg"), "c");
        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg"),
            TestRecords.Referenced(referencedPath)
        ]);

        var renamedFolder = await _organizer.RenameFolderAsync(library, store, "旅行", "  相册  ");

        Assert.Equal("相册", renamedFolder);
        Assert.False(Directory.Exists(Path.Combine(library.RootPath, "旅行")));
        Assert.True(File.Exists(Path.Combine(library.RootPath, "相册", "a.jpg")));
        Assert.True(File.Exists(Path.Combine(library.RootPath, "相册", "2024", "b.jpg")));
        Assert.True(File.Exists(Path.Combine(library.RootPath, "旅行2", "c.jpg")));
        Assert.True(File.Exists(referencedPath));

        var records = await store.QueryMediaAsync(new MediaQuery());

        var direct = records.Single(record => record.FileName == "a.jpg");
        Assert.Equal(Path.Combine("相册", "a.jpg"), direct.StoredPath);
        Assert.Equal("相册", direct.Folder);

        var nested = records.Single(record => record.FileName == "b.jpg");
        Assert.Equal(Path.Combine("相册", "2024", "b.jpg"), nested.StoredPath);
        Assert.Equal(Path.Combine("相册", "2024"), nested.Folder);

        // 名字只是以重命名后名称开头的文件夹，其记录保持不变。
        var sibling = records.Single(record => record.FileName == "c.jpg");
        Assert.Equal(Path.Combine("旅行2", "c.jpg"), sibling.StoredPath);

        var referenced = records.Single(record => record.LocationKind == MediaLocationKind.Referenced);
        Assert.Equal(referencedPath, referenced.StoredPath);
    }

    [Fact]
    public async Task RenameFolderCanChangeOnlyTheCase()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "travel", "a.jpg"), "content");
        var inserted = await store.AddMediaAsync(
            [TestRecords.Library(Path.Combine("travel", "a.jpg"), "a.jpg")]);

        var renamedFolder = await _organizer.RenameFolderAsync(library, store, "travel", "Travel");

        Assert.Equal("Travel", renamedFolder);
        Assert.Contains("Travel", Directory.GetDirectories(library.RootPath).Select(Path.GetFileName));

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(inserted[0].Id, record.Id);
        Assert.Equal(Path.Combine("Travel", "a.jpg"), record.StoredPath);
        Assert.Equal("Travel", record.Folder);
    }

    [Fact]
    public async Task RenameFolderRejectsAnExistingTarget()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "相册", "b.jpg"), "b");

        await store.AddMediaAsync([TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg")]);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _organizer.RenameFolderAsync(library, store, "旅行", "相册"));

        Assert.Equal("文件夹“相册”已存在。", exception.Message);
        Assert.True(Directory.Exists(Path.Combine(library.RootPath, "旅行")));
        Assert.True(File.Exists(Path.Combine(library.RootPath, "相册", "b.jpg")));
        Assert.Equal(
            Path.Combine("旅行", "a.jpg"),
            (await store.QueryMediaAsync(new MediaQuery())).Single().StoredPath);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData(".")]
    [InlineData("..")]
    [InlineData("a\\b")]
    [InlineData("a/b")]
    [InlineData("a:b")]
    [InlineData("末尾.")]
    public async Task RenameFolderRejectsInvalidNames(string name)
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "content");
        await store.AddMediaAsync([TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg")]);

        await Assert.ThrowsAnyAsync<Exception>(
            () => _organizer.RenameFolderAsync(library, store, "旅行", name));

        Assert.True(Directory.Exists(Path.Combine(library.RootPath, "旅行")));
        Assert.Equal(
            Path.Combine("旅行", "a.jpg"),
            (await store.QueryMediaAsync(new MediaQuery())).Single().StoredPath);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData(".")]
    [InlineData("..")]
    [InlineData(Library.DataDirectoryName)]
    public async Task RenameFolderRejectsTheLibraryRootAndFoldersOutsideTheLibrary(string folder)
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await Assert.ThrowsAnyAsync<Exception>(
            () => _organizer.RenameFolderAsync(library, store, folder, "重命名"));
    }

    [Fact]
    public async Task RenameFolderReportsMissingFolders()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var exception = await Assert.ThrowsAsync<DirectoryNotFoundException>(
            () => _organizer.RenameFolderAsync(library, store, "旅行", "相册"));

        Assert.Contains("旅行", exception.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task RenameFolderRollsTheFolderBackWhenTheRecordsCannotBeUpdated()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // 目标文件夹只存在于数据库中，因此磁盘上的文件夹可以重命名，但它新记录的
        // 唯一路径已经被占用。
        var source = workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "moving");
        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("相册", "a.jpg"), "a.jpg")
        ]);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => _organizer.RenameFolderAsync(library, store, "旅行", "相册"));

        Assert.Contains("记录更新失败", exception.Message, StringComparison.Ordinal);
        Assert.True(File.Exists(source));
        Assert.False(Directory.Exists(Path.Combine(library.RootPath, "相册")));
        Assert.Equal(
            Path.Combine("旅行", "a.jpg"),
            (await store.QueryMediaAsync(new MediaQuery())).Single(record => record.Id == inserted[0].Id).StoredPath);
    }

    [Fact]
    public async Task DeleteFolderRemovesTheFolderItsContentsAndTheRecords()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "旅行", "2024", "b.jpg"), "b");
        workspace.CreateFile(Path.Combine("Library", "旅行", "2024", "笔记.txt"), "not imported");
        workspace.CreateFile(Path.Combine("Library", "旅行2", "c.jpg"), "c");
        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "gone.jpg"), "gone.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg"),
            TestRecords.Referenced(referencedPath)
        ]);

        var removedThumbnail = workspace.CreateFile(
            Path.Combine("Library", Library.DataDirectoryName, Library.ThumbnailDirectoryName, inserted[0].Id + ".jpg"),
            "thumbnail");
        var keptThumbnail = workspace.CreateFile(
            Path.Combine("Library", Library.DataDirectoryName, Library.ThumbnailDirectoryName, inserted[3].Id + ".jpg"),
            "thumbnail");

        var (organizer, _, deletedFolders) = CreateRecordingOrganizer();

        var removedCount = await organizer.DeleteFolderAsync(library, store, "旅行");

        Assert.Equal(3, removedCount);
        Assert.Equal(Path.Combine(library.RootPath, "旅行"), Assert.Single(deletedFolders));

        // 该文件夹及其中的一切都不在了，包括从未导入过的文件。
        Assert.False(Directory.Exists(Path.Combine(library.RootPath, "旅行")));
        Assert.True(File.Exists(Path.Combine(library.RootPath, "旅行2", "c.jpg")));
        Assert.True(File.Exists(referencedPath));
        Assert.False(File.Exists(removedThumbnail));
        Assert.True(File.Exists(keptThumbnail));

        var remaining = await store.QueryMediaAsync(new MediaQuery());
        var remainingPaths = remaining.Select(record => record.StoredPath).ToList();

        Assert.Equal(2, remaining.Count);
        Assert.Contains(Path.Combine("旅行2", "c.jpg"), remainingPaths);
        Assert.Contains(referencedPath, remainingPaths);
    }

    [Fact]
    public async Task DeleteFolderKeepsTheRecordsWhenTheFolderCannotBeDeleted()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");
        await store.AddMediaAsync([TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg")]);

        var organizer = new LibraryOrganizer(_ => throw new IOException("文件正被占用。"));

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => organizer.DeleteFolderAsync(library, store, "旅行"));

        Assert.Contains("文件正被占用。", exception.Message, StringComparison.Ordinal);
        Assert.True(Directory.Exists(Path.Combine(library.RootPath, "旅行")));
        Assert.Single(await store.QueryMediaAsync(new MediaQuery()));
    }

    [Fact]
    public async Task DeleteFolderRejectsTheLibraryRootAndFoldersOutsideTheLibrary()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var (organizer, _, deletedFolders) = CreateRecordingOrganizer();

        foreach (var folder in new[] { string.Empty, "   ", ".", "..", Library.DataDirectoryName })
        {
            await Assert.ThrowsAsync<ArgumentException>(
                () => organizer.DeleteFolderAsync(library, store, folder));
        }

        Assert.Empty(deletedFolders);
        Assert.True(Directory.Exists(library.RootPath));
        Assert.True(Directory.Exists(library.DataDirectory));
    }

    [Fact]
    public async Task DeleteFolderRemovesTheRecordsWhenTheFolderIsAlreadyGone()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // 「旅行」被手动移出了资源库：它的记录仍在，但文件夹已经不存在了。
        workspace.CreateFile(Path.Combine("Library", "旅行2", "c.jpg"), "c");

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg")
        ]);

        var removedThumbnail = workspace.CreateFile(
            Path.Combine("Library", Library.DataDirectoryName, Library.ThumbnailDirectoryName, inserted[0].Id + ".jpg"),
            "thumbnail");
        var keptThumbnail = workspace.CreateFile(
            Path.Combine("Library", Library.DataDirectoryName, Library.ThumbnailDirectoryName, inserted[2].Id + ".jpg"),
            "thumbnail");

        var (organizer, _, deletedFolders) = CreateRecordingOrganizer();

        var removedCount = await organizer.DeleteFolderAsync(library, store, "旅行");

        // 磁盘上已无内容可送往回收站，但记录和缩略图都已被清除。
        Assert.Equal(2, removedCount);
        Assert.Empty(deletedFolders);
        Assert.False(File.Exists(removedThumbnail));
        Assert.True(File.Exists(keptThumbnail));

        var remaining = Assert.Single(await store.QueryMediaAsync(new MediaQuery()));
        Assert.Equal(Path.Combine("旅行2", "c.jpg"), remaining.StoredPath);
    }

    [Fact]
    public async Task DeleteMediaFilesRemovesLibraryFilesAndTreatsMissingOnesAsRemoved()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var present = workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");
        var referenced = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "gone.jpg"), "gone.jpg"),
            TestRecords.Referenced(referenced),
            TestRecords.Referenced(Path.Combine(workspace.Path, "外部", "gone.jpg"))
        ]);

        var (organizer, deletedFiles, _) = CreateRecordingOrganizer();

        var result = await organizer.DeleteMediaFilesAsync(library, records);

        // 每条记录都可以移除：存在的文件被删除，缺失的文件本就不在，而外部引用的
        // 文件永远不会被触碰。
        Assert.Equal(records.Select(record => record.Id).Order(), result.RemovableIds.Order());
        Assert.Empty(result.Failures);
        Assert.Equal(present, Assert.Single(deletedFiles));

        Assert.False(File.Exists(present));
        Assert.True(File.Exists(referenced));

        // 文件已不存在的记录可以被移除，与「移出资源库」流程完全一致。
        await store.RemoveMediaAsync(result.RemovableIds);

        Assert.Empty(await store.QueryMediaAsync(new MediaQuery()));
    }

    [Fact]
    public async Task DeleteMediaFilesKeepsTheRecordWhenTheFileCannotBeDeleted()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");

        var organizer = new LibraryOrganizer(
            _ => throw new IOException("文件正被占用。"),
            _ => { });

        var result = await organizer.DeleteMediaFilesAsync(
            library,
            [TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg")]);

        Assert.Empty(result.RemovableIds);
        Assert.Equal("a.jpg：文件正被占用。", Assert.Single(result.Failures));
    }

    [Fact]
    public async Task DeleteMediaFilesTreatsAFileThatDisappearedBeforeDeletionAsRemoved()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");

        var organizer = new LibraryOrganizer(
            _ => throw new FileNotFoundException("找不到文件。"),
            _ => { });

        var result = await organizer.DeleteMediaFilesAsync(
            library,
            [TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg")]);

        Assert.Single(result.RemovableIds);
        Assert.Empty(result.Failures);
    }

    [Fact]
    public async Task DeleteMediaFilesReportsProgressForEveryRecord()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "旅行", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "旅行", "gone.jpg"), "gone");

        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "missing.jpg"), "missing.jpg"),
            TestRecords.Referenced(referencedPath)
        ]);

        var (organizer, _, _) = CreateRecordingOrganizer();
        var progress = new InlineProgress<MediaOperationProgress>();

        await organizer.DeleteMediaFilesAsync(library, records, progress);

        // 第一个文件之前报告一次，之后每条记录报告一次，包括缺失的资源库文件
        // 和从未被触碰的外部引用文件。
        Assert.Equal(
            [
                new MediaOperationProgress(3, 0),
                new MediaOperationProgress(3, 1),
                new MediaOperationProgress(3, 2),
                new MediaOperationProgress(3, 3)
            ],
            progress.Values);
    }

    [Fact]
    public async Task RenameBatchNamesTheFilesInOrderAndUpdatesTheRecords()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var first = workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        var second = workspace.CreateFile(Path.Combine("Library", "照片", "b.jpg"), "b");
        var third = workspace.CreateFile(Path.Combine("Library", "照片", "c.jpg"), "c");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("照片", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("照片", "c.jpg"), "c.jpg")
        ]);

        var progress = new InlineProgress<MediaOperationProgress>();
        var result = await _organizer.RenameMediaBatchAsync(library, store, records, "  假期  ", progress);

        Assert.Equal(3, result.RenamedCount);
        Assert.Equal(0, result.SkippedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.Empty(result.Errors);

        var folder = Path.Combine(library.RootPath, "照片");
        Assert.False(File.Exists(first));
        Assert.False(File.Exists(second));
        Assert.False(File.Exists(third));
        Assert.Equal("a", await File.ReadAllTextAsync(Path.Combine(folder, "假期 (1).jpg")));
        Assert.Equal("b", await File.ReadAllTextAsync(Path.Combine(folder, "假期 (2).jpg")));
        Assert.Equal("c", await File.ReadAllTextAsync(Path.Combine(folder, "假期 (3).jpg")));

        var stored = (await store.QueryMediaAsync(new MediaQuery())).ToDictionary(record => record.Id);

        Assert.Equal("假期 (1).jpg", stored[records[0].Id].FileName);
        Assert.Equal("假期 (2).jpg", stored[records[1].Id].FileName);
        Assert.Equal("假期 (3).jpg", stored[records[2].Id].FileName);
        Assert.All(stored.Values, record => Assert.Equal("照片", record.Folder));
        Assert.Equal(
            [
                new MediaOperationProgress(3, 0),
                new MediaOperationProgress(3, 1),
                new MediaOperationProgress(3, 2),
                new MediaOperationProgress(3, 3)
            ],
            progress.Values);
    }

    [Fact]
    public async Task RenameBatchSkipsReferencedFiles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "照片", "b.jpg"), "b");
        var referencedPath = workspace.CreateFile(Path.Combine("外部", "ref.jpg"), "referenced");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Referenced(referencedPath),
            TestRecords.Library(Path.Combine("照片", "b.jpg"), "b.jpg")
        ]);

        var result = await _organizer.RenameMediaBatchAsync(library, store, records, "假期");

        Assert.Equal(2, result.RenamedCount);
        Assert.Equal(1, result.SkippedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.True(File.Exists(referencedPath));

        var folder = Path.Combine(library.RootPath, "照片");
        Assert.True(File.Exists(Path.Combine(folder, "假期 (1).jpg")));
        Assert.True(File.Exists(Path.Combine(folder, "假期 (2).jpg")));

        var referenced = (await store.QueryMediaAsync(new MediaQuery())).Single(record => record.Id == records[1].Id);
        Assert.Equal(referencedPath, referenced.StoredPath);
    }

    [Fact]
    public async Task RenameBatchReportsMissingFilesWithoutRenumberingTheRest()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "照片", "b.jpg"), "b");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("照片", "gone.jpg"), "gone.jpg"),
            TestRecords.Library(Path.Combine("照片", "b.jpg"), "b.jpg")
        ]);

        var result = await _organizer.RenameMediaBatchAsync(library, store, records, "假期");

        Assert.Equal(2, result.RenamedCount);
        Assert.Equal(1, result.FailedCount);
        Assert.Contains("gone.jpg", Assert.Single(result.Errors), StringComparison.Ordinal);

        // 缺失的文件不占用编号：其余文件的编号保持连续。
        var folder = Path.Combine(library.RootPath, "照片");
        Assert.True(File.Exists(Path.Combine(folder, "假期 (1).jpg")));
        Assert.True(File.Exists(Path.Combine(folder, "假期 (2).jpg")));
    }

    [Fact]
    public async Task RenameBatchSkipsNamesThatAreAlreadyInUse()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        workspace.CreateFile(Path.Combine("Library", "照片", "b.jpg"), "b");
        var existing = workspace.CreateFile(Path.Combine("Library", "照片", "假期 (1).jpg"), "existing");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("照片", "b.jpg"), "b.jpg")
        ]);

        var result = await _organizer.RenameMediaBatchAsync(library, store, records, "假期");

        Assert.Equal(2, result.RenamedCount);

        var folder = Path.Combine(library.RootPath, "照片");
        Assert.Equal("existing", await File.ReadAllTextAsync(existing));
        Assert.Equal("a", await File.ReadAllTextAsync(Path.Combine(folder, "假期 (2).jpg")));
        Assert.Equal("b", await File.ReadAllTextAsync(Path.Combine(folder, "假期 (3).jpg")));
    }

    [Fact]
    public async Task RenameBatchSkipsTheNamesOfFilesThatAreStillWaiting()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("Library", "照片", "a (1).jpg"), "one");
        workspace.CreateFile(Path.Combine("Library", "照片", "a (2).jpg"), "two");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a (1).jpg"), "a (1).jpg"),
            TestRecords.Library(Path.Combine("照片", "a (2).jpg"), "a (2).jpg")
        ]);

        // 按显示顺序，两个文件正好想要对方的名字。仍被尚未重命名的文件占用的名字
        // 会被跳过，因此两个文件都不会被覆盖，也不会出现两条记录短暂共用同一个路径。
        var result = await _organizer.RenameMediaBatchAsync(
            library,
            store,
            [records[1], records[0]],
            "a (1)");

        Assert.Equal(2, result.RenamedCount);
        Assert.Equal(0, result.FailedCount);
        Assert.Empty(result.Errors);

        var folder = Path.Combine(library.RootPath, "照片");
        Assert.Equal("two", await File.ReadAllTextAsync(Path.Combine(folder, "a (3).jpg")));
        Assert.Equal("one", await File.ReadAllTextAsync(Path.Combine(folder, "a (4).jpg")));
        Assert.Equal(2, Directory.GetFiles(folder).Length);

        var renamed = (await store.QueryMediaAsync(new MediaQuery())).ToDictionary(record => record.Id);
        Assert.Equal("a (3).jpg", renamed[records[1].Id].FileName);
        Assert.Equal("a (4).jpg", renamed[records[0].Id].FileName);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("a\\b")]
    [InlineData("a/b")]
    [InlineData("a:b")]
    [InlineData("..")]
    [InlineData("末尾.")]
    [InlineData("CON")]
    public async Task RenameBatchRejectsInvalidNamesBeforeTouchingTheFiles(string name)
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var first = workspace.CreateFile(Path.Combine("Library", "照片", "a.jpg"), "a");
        var second = workspace.CreateFile(Path.Combine("Library", "照片", "b.jpg"), "b");

        var records = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("照片", "b.jpg"), "b.jpg")
        ]);

        await Assert.ThrowsAnyAsync<ArgumentException>(
            () => _organizer.RenameMediaBatchAsync(library, store, records, name));

        Assert.True(File.Exists(first));
        Assert.True(File.Exists(second));

        var stored = (await store.QueryMediaAsync(new MediaQuery()))
            .OrderBy(record => record.FileName, StringComparer.Ordinal)
            .Select(record => record.FileName)
            .ToArray();

        Assert.Equal(["a.jpg", "b.jpg"], stored);
    }
}
