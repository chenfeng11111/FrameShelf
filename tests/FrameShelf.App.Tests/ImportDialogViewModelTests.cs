using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Tests;

/// <summary>
/// 把文件或文件夹拖放到浏览区会打开导入弹窗，拖放的来源已经在
/// 其来源列表里。弹窗本身没有变化：用户仍需选择复制、剪切或引用，
/// 目标文件夹默认取文件夹树中选中的那一项。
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

        // 只有受支持的那部分拖放内容会进入弹窗。
        var dropped = BrowseDropRules.AcceptedPaths([image, video, folder, text]);
        Assert.Equal([image, video, folder], dropped);

        using var dialog = CreateDialog(library, store, "旅行", dropped);

        Assert.Equal(dropped, dialog.Sources);

        // 拖放并不决定文件的导入方式：弹窗和「导入…」按钮一样默认打开为复制模式，
        // 而且所有模式仍然可以手动选择。
        Assert.True(dialog.IsCopyMode);
        Assert.False(dialog.IsMoveMode);
        Assert.False(dialog.IsReferenceMode);
        Assert.Contains("旅行", dialog.TargetSummary);

        await WaitUntilAsync(() => !dialog.IsEnumerating);

        // a.jpg + b.mp4 + c.png；notes.txt 不是媒体文件。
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

        // 拖放到浏览区的文件与通过「添加文件…」选择的文件是同一种来源。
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

        // 拖放到浏览区的文件夹与「添加文件夹…」完全一样，只作为一条文件夹来源保留：
        // 不会展开成其中的媒体文件。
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

        // 单个文件直接落在选中的文件夹里，而文件夹来源会在目标下保留
        // 它自己的目录。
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

        // 拖放的文件直接放入选中的文件夹……
        Assert.Contains(Path.Combine("旅行", "b.jpg"), storedPaths);

        // ……而拖放的文件夹则在它下面重建，就像在弹窗里选择的文件夹一样。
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

        // 复制会保留原文件，因此不需要任何确认：弹窗默认就是复制模式，
        // 只有剪切足够危险，才需要事先询问。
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

        // 剪切确认的缺失绝不能让人费解：在来源列表还在扫描、开始按钮尚未可按时，
        // 模式就已经显示在界面上。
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
        // 弹窗在后台扫描来源，没有可等待的完成任务。
        var deadline = DateTime.UtcNow.AddSeconds(15);

        while (!condition())
        {
            Assert.True(DateTime.UtcNow < deadline, "等待导入来源扫描完成超时。");
            await Task.Delay(20);
        }
    }

    private sealed class FakeDialogs : IDialogService
    {
        /// <summary>「添加文件…」选择器返回的文件（如果有）。</summary>
        public IReadOnlyList<string>? Files { get; init; }

        /// <summary>「添加文件夹…」选择器返回的文件夹（如果有）。</summary>
        public IReadOnlyList<string>? Folders { get; init; }

        /// <summary>对确认询问的回答；false 表示用户拒绝。</summary>
        public bool ConfirmResult { get; init; } = true;

        /// <summary>视图模型按顺序请求过的所有确认消息。</summary>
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
