using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

/// <summary>
/// A drop onto the browser opens the import dialog with the dropped files and folders already in
/// its source list. The dialog itself is unchanged: the user still picks copy, move or reference,
/// and the target folder defaults to the one selected in the tree.
/// </summary>
public sealed class ImportDialogViewModelTests
{
    [Fact]
    public async Task DroppedSourcesFillTheSourceListAndTheModeStaysTheUsersChoice()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image-a");
        var video = workspace.CreateFile(Path.Combine("clips", "b.mp4"), new byte[] { 1, 2, 3 });
        var folder = workspace.Combine("相册");
        workspace.CreateFile(Path.Combine("相册", "c.png"), "image-c");
        var text = workspace.CreateFile("notes.txt", "text");

        // Only the supported part of the payload reaches the dialog.
        var dropped = BrowseDropRules.AcceptedPaths([image, video, folder, text]);
        Assert.Equal([image, video, folder], dropped);

        using var dialog = CreateDialog(library, store, "旅行", dropped);

        Assert.Equal(dropped, dialog.Sources);

        // The drop does not decide how the files are imported: the dialog opens on copy, like the
        // "导入…" button, and every mode can still be picked.
        Assert.True(dialog.IsCopyMode);
        Assert.False(dialog.IsMoveMode);
        Assert.False(dialog.IsReferenceMode);
        Assert.Contains("旅行", dialog.TargetSummary);

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        // a.jpg + b.mp4 + c.png; notes.txt is not a media file.
        Assert.Equal(3, dialog.CandidateCount);
        Assert.True(dialog.CanStart);
    }

    [Fact]
    public async Task ADroppedFolderIsCopiedIntoTheSelectedFolderInCopyMode()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var folder = workspace.Combine("来源");
        var sourceFile = workspace.CreateFile(Path.Combine("来源", "旅行", "a.jpg"), "image-a");
        workspace.CreateFile(Path.Combine("来源", "notes.txt"), "text");

        using var dialog = CreateDialog(library, store, "导入", BrowseDropRules.AcceptedPaths([folder]));
        await WaitUntilAsync(() => !dialog.IsEnumerating);

        await dialog.StartImportCommand.ExecuteAsync(null);

        Assert.True(dialog.WasStarted);
        Assert.Contains("已复制 1 项", dialog.SummaryText);

        var record = Assert.Single(await store.QueryMediaAsync(new MediaQuery()));
        Assert.Equal(MediaLocationKind.Library, record.LocationKind);
        Assert.Equal(Path.Combine("导入", "来源", "旅行", "a.jpg"), record.StoredPath);
        Assert.True(File.Exists(record.ResolvePath(library.RootPath)));
        Assert.True(File.Exists(sourceFile));
    }

    [Fact]
    public async Task TheUserCanImportADroppedFileAsAReferenceInstead()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image-a");

        using var dialog = CreateDialog(library, store, "旅行", BrowseDropRules.AcceptedPaths([image]));
        await WaitUntilAsync(() => !dialog.IsEnumerating);

        dialog.IsReferenceMode = true;

        Assert.Contains("仅登记引用", dialog.TargetSummary);

        await dialog.StartImportCommand.ExecuteAsync(null);

        Assert.True(dialog.WasStarted);

        var record = Assert.Single(await store.QueryMediaAsync(new MediaQuery()));
        Assert.Equal(MediaLocationKind.Referenced, record.LocationKind);
        Assert.Equal(image, record.StoredPath);
        Assert.True(File.Exists(image));
    }

    [Fact]
    public async Task OpeningTheDialogWithoutADropStartsWithAnEmptySourceList()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        using var dialog = CreateDialog(library, store, "旅行", initialSources: null);

        Assert.Empty(dialog.Sources);
        Assert.False(dialog.IsEnumerating);
        Assert.False(dialog.CanStart);
        Assert.Contains("旅行", dialog.TargetSummary);
    }

    [Fact]
    public async Task ADroppedFileIsAddedLikeTheAddFilesButton()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image-a");

        using var picked = CreateDialog(
            library,
            store,
            "旅行",
            initialSources: null,
            new FakeDialogs { Files = [image] });

        picked.AddFilesCommand.Execute(null);

        using var dropped = CreateDialog(library, store, "旅行", BrowseDropRules.AcceptedPaths([image]));

        // A file dropped onto the browser is the same source as one chosen with "添加文件…".
        Assert.Equal([image], picked.Sources);
        Assert.Equal(picked.Sources, dropped.Sources);

        await WaitUntilAsync(() => !picked.IsEnumerating && !dropped.IsEnumerating);

        Assert.Equal(picked.CandidateCount, dropped.CandidateCount);
        Assert.Equal(1, dropped.CandidateCount);
    }

    [Fact]
    public async Task ADroppedFolderIsAddedLikeTheAddFoldersButton()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var folder = workspace.Combine("相册");
        workspace.CreateFile(Path.Combine("相册", "旅行", "a.jpg"), "image-a");
        workspace.CreateFile(Path.Combine("相册", "b.mp4"), new byte[] { 1, 2, 3 });

        using var picked = CreateDialog(
            library,
            store,
            "旅行",
            initialSources: null,
            new FakeDialogs { Folders = [folder] });

        picked.AddFoldersCommand.Execute(null);

        using var dropped = CreateDialog(library, store, "旅行", BrowseDropRules.AcceptedPaths([folder]));

        // A folder dropped onto the browser stays one folder source, exactly like "添加文件夹…":
        // it is not expanded into the media files inside it.
        Assert.Equal([folder], picked.Sources);
        Assert.Equal(picked.Sources, dropped.Sources);

        await WaitUntilAsync(() => !picked.IsEnumerating && !dropped.IsEnumerating);

        Assert.Equal(picked.CandidateCount, dropped.CandidateCount);
        Assert.Equal(2, dropped.CandidateCount);
    }

    [Fact]
    public async Task ADroppedFileIsCopiedIntoTheSelectedFolderWithoutAnExtraLevel()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image-a");

        using var dialog = CreateDialog(library, store, "旅行", BrowseDropRules.AcceptedPaths([image]));
        await WaitUntilAsync(() => !dialog.IsEnumerating);

        await dialog.StartImportCommand.ExecuteAsync(null);

        var record = Assert.Single(await store.QueryMediaAsync(new MediaQuery()));

        // A single file lands in the selected folder itself, unlike a folder source which keeps
        // its own directory below the target.
        Assert.Equal(Path.Combine("旅行", "a.jpg"), record.StoredPath);
        Assert.True(File.Exists(record.ResolvePath(library.RootPath)));
        Assert.True(File.Exists(image));
    }

    [Fact]
    public async Task AFileAndAFolderInOneDropKeepTheirOwnImportShape()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var file = workspace.CreateFile("b.jpg", "image-b");
        var folder = workspace.Combine("来源");
        workspace.CreateFile(Path.Combine("来源", "旅行", "a.jpg"), "image-a");

        using var dialog = CreateDialog(
            library,
            store,
            "旅行",
            BrowseDropRules.AcceptedPaths([file, folder]));

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        Assert.Equal(2, dialog.CandidateCount);

        await dialog.StartImportCommand.ExecuteAsync(null);

        var storedPaths = (await store.QueryMediaAsync(new MediaQuery()))
            .Select(record => record.StoredPath)
            .ToList();

        Assert.Equal(2, storedPaths.Count);

        // The dropped file goes straight into the selected folder ...
        Assert.Contains(Path.Combine("旅行", "b.jpg"), storedPaths);

        // ... while the dropped folder is rebuilt below it like a folder picked in the dialog.
        Assert.Contains(Path.Combine("旅行", "来源", "旅行", "a.jpg"), storedPaths);
    }

    [Fact]
    public async Task CopyModeIsTheDefaultAndAsksForNoConfirmation()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var folder = workspace.Combine("来源");
        var sourceFile = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "image-a");
        var dialogs = new FakeDialogs();

        using var dialog = CreateDialog(library, store, "旅行", [folder], dialogs);

        Assert.Equal(ImportMode.Copy, dialog.SelectedMode);

        await WaitUntilAsync(() => !dialog.IsEnumerating);
        await dialog.StartImportCommand.ExecuteAsync(null);

        // Copying keeps the originals, so nothing has to be confirmed: the dialog is on copy by
        // default and only a move is dangerous enough to ask first.
        Assert.Empty(dialogs.ConfirmMessages);
        Assert.True(dialog.WasStarted);
        Assert.True(File.Exists(sourceFile));
        Assert.Contains("已复制 1 项", dialog.SummaryText);
    }

    [Fact]
    public async Task MoveModeAsksOnceAndTellsHowManyFilesLeaveTheirPlace()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var folder = workspace.Combine("来源");
        var first = workspace.CreateFile(Path.Combine("来源", "a.jpg"), "image-a");
        var second = workspace.CreateFile(Path.Combine("来源", "b.jpg"), "image-b");
        var dialogs = new FakeDialogs();

        using var dialog = CreateDialog(library, store, "旅行", [folder], dialogs);

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        dialog.IsMoveMode = true;

        Assert.Equal(ImportMode.Move, dialog.SelectedMode);
        Assert.Equal("开始剪切", dialog.StartButtonText);
        Assert.Contains("移走", dialog.ModeBanner);

        await dialog.StartImportCommand.ExecuteAsync(null);

        var message = Assert.Single(dialogs.ConfirmMessages);
        Assert.Contains("2 个文件", message);
        Assert.Contains("无法恢复", message);

        Assert.True(dialog.WasStarted);
        Assert.False(File.Exists(first));
        Assert.False(File.Exists(second));
        Assert.Equal(2, (await store.QueryMediaAsync(new MediaQuery())).Count);
        Assert.Contains("已剪切 2 项", dialog.SummaryText);
        Assert.Contains("原文件已从原位置移走", dialog.SummaryText);
    }

    [Fact]
    public async Task DecliningTheMoveConfirmationImportsNothing()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image-a");
        var dialogs = new FakeDialogs { ConfirmResult = false };

        using var dialog = CreateDialog(library, store, "旅行", [image], dialogs);

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        dialog.IsMoveMode = true;
        await dialog.StartImportCommand.ExecuteAsync(null);

        Assert.Single(dialogs.ConfirmMessages);
        Assert.False(dialog.WasStarted);
        Assert.Empty(await store.QueryMediaAsync(new MediaQuery()));
        Assert.True(File.Exists(image));
    }

    [Fact]
    public async Task TheDialogNamesTheModeItWouldRunBeforeAnythingStarts()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = workspace.CreateFile("a.jpg", "image-a");

        using var dialog = CreateDialog(library, store, "旅行", [image]);

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        // A missing cut confirmation must never be a mystery: the mode is on screen while the
        // source list is still being scanned, before the start button can be pressed.
        Assert.Equal("开始复制", dialog.StartButtonText);
        Assert.Contains("复制到资源库", dialog.ModeBanner);
        Assert.Contains("原文件保留在原位置", dialog.ModeBanner);

        dialog.IsMoveMode = true;

        Assert.Equal("开始剪切", dialog.StartButtonText);
        Assert.Contains("剪切到资源库", dialog.ModeBanner);
        Assert.Contains("无法撤销", dialog.ModeBanner);

        dialog.IsReferenceMode = true;

        Assert.Equal(ImportMode.Reference, dialog.SelectedMode);
        Assert.Equal("开始登记引用", dialog.StartButtonText);
        Assert.Contains("仅登记外部引用", dialog.ModeBanner);
    }

    [Fact]
    public async Task ACandidateListStatesHowMuchDataItCovers()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        workspace.CreateFile(Path.Combine("来源", "a.jpg"), new byte[600]);
        workspace.CreateFile(Path.Combine("来源", "b.jpg"), new byte[600]);

        using var dialog = CreateDialog(library, store, "旅行", [workspace.Combine("来源")]);

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        Assert.Equal(2, dialog.CandidateCount);
        Assert.Contains("2 个候选媒体文件", dialog.CandidateText);
        Assert.Contains("1.2 KB", dialog.CandidateText);
    }

    private static ImportDialogViewModel CreateDialog(
        Library library,
        ILibraryStore store,
        string? targetFolder,
        IReadOnlyList<string>? initialSources,
        FakeDialogs? dialogs = null) =>
        new(
            library,
            store,
            new ImportService(new FolderScanner()),
            dialogs ?? new FakeDialogs(),
            targetFolder,
            initialSources);

    private static async Task WaitUntilAsync(Func<bool> condition)
    {
        // The dialog scans its sources in the background; there is no completion task to await.
        var deadline = DateTime.UtcNow.AddSeconds(15);

        while (!condition())
        {
            Assert.True(DateTime.UtcNow < deadline, "等待导入来源扫描完成超时。");
            await Task.Delay(20);
        }
    }

    private sealed class FakeDialogs : IDialogService
    {
        /// <summary>Files the "添加文件…" picker returns, if any.</summary>
        public IReadOnlyList<string>? Files { get; init; }

        /// <summary>Folders the "添加文件夹…" picker returns, if any.</summary>
        public IReadOnlyList<string>? Folders { get; init; }

        /// <summary>Answer to a confirmation question; false is the user declining.</summary>
        public bool ConfirmResult { get; init; } = true;

        /// <summary>Every confirmation message the view model asked for, in order.</summary>
        public List<string> ConfirmMessages { get; } = [];

        public string? PickFolder(string title, string? initialDirectory = null) => null;

        public IReadOnlyList<string>? PickMediaFiles(string title = "选择媒体文件") => Files;

        public IReadOnlyList<string>? PickFolders(string title = "选择文件夹") => Folders;

        public bool Confirm(string message, string title = "FrameShelf")
        {
            ConfirmMessages.Add(message);
            return ConfirmResult;
        }

        public void ShowError(string message, string title = "FrameShelf")
        {
        }

        public string? PromptText(string title, string label, string initialValue = "") => null;

        public string? PromptRatingNote(string initialValue = "") => null;

        public NewLibraryRequest? CreateLibrary(string? initialFolder = null) => null;

        public bool ShowImportDialog(ImportDialogViewModel viewModel) =>
            throw new NotSupportedException("对话框只由主窗口打开。");

        public DuplicateDialogResult? ShowDuplicateVideosDialog(DuplicateVideosDialogViewModel viewModel) =>
            throw new NotSupportedException("对话框只由主窗口打开。");

        public MoveToRequest? PickLibraryFolder(
            string title,
            IReadOnlyList<string> folders,
            string? initialFolder) => null;

        public IReadOnlyList<Tag>? PickTagsToAdd(
            IReadOnlyList<Tag> libraryTags,
            IReadOnlyList<TagGroup> tagGroups,
            IReadOnlyCollection<long> assignedTagIds,
            IReadOnlyCollection<long> partiallyAssignedTagIds,
            int mediaCount) => null;
    }
}
