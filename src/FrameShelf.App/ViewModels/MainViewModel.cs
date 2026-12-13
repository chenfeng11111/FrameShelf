using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Data.Common;
using System.Diagnostics;
using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The main window view model: library lifecycle, layout preferences and the orchestration of the
/// folder tree, browser, tag manager, preview and detail panels.
/// </summary>
public partial class MainViewModel : ObservableObject
{
    private readonly AppServices _services;
    private readonly ILibraryService _libraryService;
    private readonly IImportService _importService;
    private readonly ILibraryOrganizer _libraryOrganizer;
    private readonly IDuplicateScanService _duplicateScanService;
    private readonly IAppSettingsService _settings;
    private readonly IDialogService _dialogs;
    private readonly IThumbnailService _thumbnailService;
    private readonly IMetadataService _metadataService;
    private readonly ThumbnailLoader _thumbnailLoader;

    private ILibraryStore? _store;
    private Library? _currentLibrary;
    private MetadataIndexer? _metadataIndexer;

    /// <summary>
    /// The folder the running duration extraction was requested for, or null when nothing is being
    /// read. The browser is re-sorted only when the walk for this folder is over.
    /// </summary>
    private (MediaLocationKind Kind, string Folder)? _metadataScope;

    private CancellationTokenSource? _libraryCancellation;
    private CancellationToken _libraryToken;
    private int _storeGeneration;

    /// <summary>
    /// True while the folder order recorded in the library is being applied, so that restoring it
    /// does not immediately write it back.
    /// </summary>
    private bool _isRestoringFolderOrder;

    /// <summary>Creates the main view model using the services from the composition root.</summary>
    public MainViewModel(AppServices services)
    {
        ArgumentNullException.ThrowIfNull(services);

        _services = services;
        _libraryService = services.LibraryService;
        _importService = services.ImportService;
        _libraryOrganizer = services.LibraryOrganizer;
        _duplicateScanService = services.DuplicateScanService;
        _settings = services.Settings;
        _dialogs = services.Dialogs;
        _thumbnailService = services.ThumbnailService;
        _metadataService = services.MetadataService;
        _thumbnailLoader = new ThumbnailLoader(_thumbnailService);

        Browse = new BrowseViewModel(_thumbnailLoader, _settings);
        FolderTree = new FolderTreeViewModel();
        TagManager = new TagManagerViewModel(this);
        Detail = new DetailViewModel(this, services.MetadataService);
        Preview = new PreviewViewModel(services);
        Preview.StatusRequested += message => SetStatus(message);

        FolderTree.Initialize(OnFolderSelected);
        FolderTree.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(FolderTreeViewModel.SelectedNode))
            {
                DeleteFolderCommand.NotifyCanExecuteChanged();
                RenameFolderCommand.NotifyCanExecuteChanged();
                PinFolderCommand.NotifyCanExecuteChanged();
                FindDuplicatesCommand.NotifyCanExecuteChanged();
            }
            else if (e.PropertyName == nameof(FolderTreeViewModel.SelectedSortOption))
            {
                // The user picked the name or the manual order: remember it for the next session.
                _ = SaveFolderOrderAsync();
            }
        };

        Browse.SelectionChanged += OnBrowseSelectionChanged;
        Browse.OpenRequested += OnBrowseOpenRequested;
        Browse.RemoveRequested += OnBrowseRemoveRequested;
        Browse.MoveRequested += OnBrowseMoveRequested;
        Browse.RenameRequested += OnBrowseRenameRequested;
        Browse.ImportRequested += OnBrowseImportRequested;
        Browse.FolderResetRequested += () =>
        {
            FolderTree.SelectRoot(notify: false);

            // "清除筛选" returns to "全部媒体" without going through the tree callback.
            ApplyMetadataIndexingScope();
        };
        Browse.ErrorOccurred += message => StatusText = message;
        Browse.PropertyChanged += OnBrowsePropertyChanged;

        RefreshRecentLibraries();
        StatusText = "请新建或打开资源库。";
    }

    public FolderTreeViewModel FolderTree { get; }

    public BrowseViewModel Browse { get; }

    public TagManagerViewModel TagManager { get; }

    public DetailViewModel Detail { get; }

    public PreviewViewModel Preview { get; }

    public ObservableCollection<RecentLibrary> RecentLibraries { get; } = [];

    /// <summary>Application settings used by the window to restore and persist its layout.</summary>
    public AppSettings Settings => _settings.Current;

    [ObservableProperty]
    private bool _hasLibrary;

    [ObservableProperty]
    private bool _isBusy;

    [ObservableProperty]
    private string _statusText = string.Empty;

    [ObservableProperty]
    private string _libraryDisplayName = "未打开资源库";

    [ObservableProperty]
    private string _windowTitle = "FrameShelf";

    [ObservableProperty]
    private int _totalMediaCount;

    [ObservableProperty]
    private string _importStatusText = string.Empty;

    /// <summary>
    /// Progress of the explicit operation in flight — moving, removing, deleting a folder or reading
    /// the library — or null when none runs. It takes precedence over the duration walk in the status
    /// bar: while the user is waiting for a command to finish, that is the progress they asked for.
    /// </summary>
    private StatusProgress? _operationProgress;

    /// <summary>Progress of the background duration extraction, empty when nothing runs.</summary>
    [ObservableProperty]
    private string _metadataIndexText = string.Empty;

    /// <summary>
    /// Progress of the background duration extraction in percent. It only describes the walk; the
    /// browser is re-sorted once, after it is over.
    /// </summary>
    [ObservableProperty]
    private double _metadataIndexPercent;

    [ObservableProperty]
    private bool _hasRecentLibraries;

    /// <summary>Text of the progress shown in the status bar, empty when nothing runs.</summary>
    public string StatusProgressText => _operationProgress?.Text ?? MetadataIndexText;

    /// <summary>Percent of the progress shown in the status bar.</summary>
    public double StatusProgressPercent => _operationProgress?.Percent ?? MetadataIndexPercent;

    /// <summary>True while the progress in the status bar has no end to advance towards.</summary>
    public bool StatusProgressIsIndeterminate => _operationProgress?.IsIndeterminate ?? false;

    /// <summary>True when the status bar shows a progress bar and its text.</summary>
    public bool HasStatusProgress => StatusProgressText.Length > 0;

    public string? CurrentLibraryPath => _currentLibrary?.RootPath;

    /// <summary>True when a library is open but contains no media at all.</summary>
    public bool IsLibraryEmpty => HasLibrary && TotalMediaCount == 0;

    internal ILibraryStore? Store => _store;

    internal IDialogService Dialogs => _dialogs;

    internal CancellationToken LibraryToken => _libraryToken;

    /// <summary>
    /// Applies command line arguments. Without <c>--library</c> the most recently used library is
    /// opened. Never throws; failures are reported in the status bar.
    /// </summary>
    public async Task InitializeAsync(string[] args)
    {
        try
        {
            RefreshRecentLibraries();

            var libraryPath = GetLibraryArgument(args);

            if (string.IsNullOrWhiteSpace(libraryPath))
            {
                libraryPath = GetMostRecentLibraryPath();
            }

            if (!string.IsNullOrWhiteSpace(libraryPath))
            {
                await OpenLibraryCoreAsync(libraryPath, showErrors: false);
                return;
            }

            StatusText = RecentLibraries.Count > 0
                ? "从“最近”中选择资源库，或者新建、打开一个资源库。"
                : "请新建或打开资源库。";
        }
        catch (Exception exception)
        {
            StatusText = $"启动失败：{exception.Message}";
        }
    }

    /// <summary>Cancels pending work and releases the open store when the window closes.</summary>
    public void Shutdown()
    {
        try
        {
            _libraryCancellation?.Cancel();
            _libraryCancellation?.Dispose();
            _libraryCancellation = null;
            StopMetadataIndexing();
            Browse.Detach();
            _store?.Dispose();
            _store = null;
            _currentLibrary = null;
            _thumbnailLoader.Dispose();
            Preview.Dispose();
        }
        catch (Exception)
        {
            // Shutdown is best effort.
        }
    }

    [RelayCommand]
    private async Task NewLibraryAsync()
    {
        if (IsBusy)
        {
            return;
        }

        var request = _dialogs.CreateLibrary();

        if (request is null)
        {
            return;
        }

        IsBusy = true;
        StatusText = "正在创建资源库…";

        try
        {
            await _libraryService.CreateAsync(request.FolderPath, request.Name);
        }
        catch (Exception exception) when (exception is InvalidOperationException
            or ArgumentException
            or IOException
            or UnauthorizedAccessException)
        {
            IsBusy = false;
            StatusText = exception.Message;
            _dialogs.ShowError(exception.Message, "新建资源库");
            return;
        }
        catch (Exception exception)
        {
            IsBusy = false;
            StatusText = $"新建资源库失败：{exception.Message}";
            _dialogs.ShowError($"新建资源库失败：{exception.Message}", "新建资源库");
            return;
        }

        IsBusy = false;
        await OpenLibraryCoreAsync(request.FolderPath, showErrors: true);
    }

    [RelayCommand]
    private async Task OpenLibraryDialogAsync()
    {
        if (IsBusy)
        {
            return;
        }

        var folder = _dialogs.PickFolder("选择资源库文件夹");

        if (folder is null)
        {
            return;
        }

        await OpenLibraryCoreAsync(folder, showErrors: true);
    }

    [RelayCommand]
    private async Task OpenRecentAsync(RecentLibrary? recent)
    {
        if (recent is null || IsBusy)
        {
            return;
        }

        if (!Directory.Exists(recent.Path))
        {
            _dialogs.ShowError("该资源库文件夹已不存在。", "打开资源库");
            _settings.RemoveRecentLibrary(recent.Path);
            SaveSettingsSafely();
            RefreshRecentLibraries();
            return;
        }

        await OpenLibraryCoreAsync(recent.Path, showErrors: true);
    }

    [RelayCommand(CanExecute = nameof(CanUseLibrary))]
    private Task ImportAsync() => ShowImportDialogAsync();

    /// <summary>
    /// Opens the import dialog for the current library and refreshes the views once the user has
    /// imported something. <paramref name="initialSources"/> are the files and folders of a drop
    /// onto the browser: they are already in the source list of the dialog, while the import mode
    /// and everything else stays the user's choice.
    /// </summary>
    private async Task ShowImportDialogAsync(IReadOnlyList<string>? initialSources = null)
    {
        var library = _currentLibrary;
        var store = _store;

        if (library is null || store is null)
        {
            return;
        }

        SetStatus("正在打开导入对话框…");

        try
        {
            var targetFolder = FolderTree.SelectedNode is { LocationKind: MediaLocationKind.Library } node
                ? node.Folder
                : null;

            var viewModel = new ImportDialogViewModel(
                library,
                store,
                _importService,
                _dialogs,
                targetFolder,
                initialSources);

            viewModel.ProgressReported += OnImportProgress;

            try
            {
                _dialogs.ShowImportDialog(viewModel);
            }
            finally
            {
                viewModel.ProgressReported -= OnImportProgress;
                viewModel.Dispose();
                ImportStatusText = string.Empty;
            }

            if (!viewModel.WasStarted)
            {
                return;
            }

            if (!string.IsNullOrWhiteSpace(viewModel.SummaryText))
            {
                StatusText = viewModel.SummaryText;
            }

            await ReloadAllAsync();

            // The imported videos have no duration yet; the duration sort, if it is the current one,
            // picks them up here.
            ApplyMetadataIndexingScope();
        }
        catch (Exception exception)
        {
            StatusText = $"导入失败：{exception.Message}";
            _dialogs.ShowError(exception.ToString(), "导入媒体");
        }
    }

    [RelayCommand(CanExecute = nameof(CanUseLibrary))]
    private async Task RefreshAsync()
    {
        // A move, removal or folder deletion in flight is already rewriting the library; reloading
        // underneath it would show a half-moved state and fight over the status bar progress.
        if (IsBusy)
        {
            return;
        }

        // An explicit refresh is the moment to ask the disk again whether the files are still there.
        Browse.ClearFileVerification();
        await ReloadAllAsync(reportProgress: true);
        ApplyMetadataIndexingScope();
        SetStatus("已刷新。");
    }

    /// <summary>Creates a subfolder under the selected library folder, or under the library root.</summary>
    [RelayCommand(CanExecute = nameof(CanUseLibrary))]
    private async Task CreateFolderAsync()
    {
        var library = _currentLibrary;

        if (library is null || IsBusy)
        {
            return;
        }

        var parent = FolderTree.SelectedNode is { LocationKind: MediaLocationKind.Library } node
            ? node.Folder
            : null;

        var hint = parent is null
            ? "将在资源库根目录下创建。"
            : $"将在“{parent}”下创建。";

        var name = _dialogs.PromptText("新建文件夹", hint);

        if (name is null)
        {
            return;
        }

        try
        {
            var created = await _libraryOrganizer.CreateFolderAsync(library, parent, name);
            await ReloadAllAsync(preserveSelection: false);
            FolderTree.SelectLibraryFolder(created);
            SetStatus($"已创建文件夹“{created}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException
            or IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            SetStatus(exception.Message);
            _dialogs.ShowError(exception.Message, "新建文件夹");
        }
    }

    /// <summary>Renames the selected library folder and keeps the media inside it registered.</summary>
    [RelayCommand(CanExecute = nameof(CanRenameFolder))]
    private async Task RenameFolderAsync()
    {
        var library = _currentLibrary;
        var store = _store;
        var node = FolderTree.SelectedNode;

        if (library is null
            || store is null
            || IsBusy
            || node is not { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 })
        {
            return;
        }

        var folder = node.Folder;
        var currentName = Path.GetFileName(folder);

        var name = _dialogs.PromptText("重命名文件夹", "新文件夹名称", currentName);

        if (name is null)
        {
            return;
        }

        // The preview may hold a file open; stop it before the folder is renamed.
        Preview.Stop();
        IsBusy = true;
        SetStatus($"正在重命名文件夹“{currentName}”…");

        try
        {
            var renamedFolder = await _libraryOrganizer.RenameFolderAsync(library, store, folder, name);

            if (string.Equals(renamedFolder, folder, StringComparison.Ordinal))
            {
                SetStatus("文件夹名未改变。");
                return;
            }

            // A renamed top-level folder keeps the position it was given with "置顶"; the recorded
            // name is updated before the tree is rebuilt so the reload already shows that position.
            FolderTree.RenameInManualOrder(folder, renamedFolder);
            await SaveFolderOrderAsync();

            await ReloadAllAsync(preserveSelection: false);
            FolderTree.SelectLibraryFolder(renamedFolder);

            SetStatus($"已将文件夹“{currentName}”重命名为“{Path.GetFileName(renamedFolder)}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or DirectoryNotFoundException
            or InvalidOperationException
            or IOException
            or UnauthorizedAccessException
            or NotSupportedException
            or DbException)
        {
            // The folder may already have been renamed even though the records could not be updated;
            // the organizer restores it, but refreshing keeps the tree and browser in sync either way.
            await ReloadAllAsync();
            SetStatus($"重命名文件夹失败：{exception.Message}");
            _dialogs.ShowError($"重命名文件夹失败：{exception.Message}", "重命名文件夹");
        }
        finally
        {
            IsBusy = false;
        }
    }

    /// <summary>Deletes the selected library folder together with everything inside it.</summary>
    [RelayCommand(CanExecute = nameof(CanDeleteFolder))]
    private async Task DeleteFolderAsync()
    {
        var library = _currentLibrary;
        var store = _store;
        var node = FolderTree.SelectedNode;

        if (library is null
            || store is null
            || IsBusy
            || node is not { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 })
        {
            return;
        }

        var folder = node.Folder;

        // A folder that was moved out of the library by hand has no files left on disk; deleting it
        // then only removes the records, which the confirmation points out.
        var folderExists = Directory.Exists(Path.Combine(library.RootPath, folder));

        var confirmed = _dialogs.Confirm(
            folderExists
                ? $"确定要删除文件夹“{folder}”吗？\n其中的所有文件和子文件夹（共 {node.RecursiveCount} 项媒体）都会被移入回收站。"
                : $"文件夹“{folder}”已不在磁盘上（可能被手动移动或删除）。\n确定要从资源库中移除它的记录吗？共 {node.RecursiveCount} 项媒体。",
            "删除文件夹");

        if (!confirmed)
        {
            return;
        }

        // The preview may hold a file open; stop it before the folder is deleted.
        Preview.Stop();
        IsBusy = true;
        SetStatus($"正在删除文件夹“{folder}”…");

        // The whole directory goes to the Recycle Bin in one call, so there is no per-file step to
        // advance the bar; the number of media it holds is what can be said about its size.
        ShowIndeterminateProgress($"正在删除文件夹“{folder}”（{node.RecursiveCount} 项媒体）…");

        try
        {
            var removedCount = await _libraryOrganizer.DeleteFolderAsync(library, store, folder);

            await ReloadAllAsync(preserveSelection: false);
            SelectParentFolder(folder);

            // A deleted folder must not keep its position in the recorded manual order.
            FolderTree.RemoveFromManualOrder(folder);
            await SaveFolderOrderAsync();

            SetStatus($"已删除文件夹“{folder}”，同时移出 {removedCount} 项媒体。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or DirectoryNotFoundException
            or InvalidOperationException
            or IOException
            or UnauthorizedAccessException
            or NotSupportedException
            or DbException)
        {
            // Files may already be gone even though the records could not be removed; refresh the views.
            await ReloadAllAsync();
            SetStatus($"删除文件夹失败：{exception.Message}");
            _dialogs.ShowError($"删除文件夹失败：{exception.Message}", "删除文件夹");
        }
        finally
        {
            ClearOperationProgress();
            IsBusy = false;
        }
    }

    /// <summary>
    /// Moves the selected top-level folder to the top of the tree and switches the folder tree to the
    /// manual order, which is recorded in the library. The order of the other folders is unchanged.
    /// </summary>
    [RelayCommand(CanExecute = nameof(CanPinFolder))]
    private async Task PinFolderAsync()
    {
        var node = FolderTree.SelectedNode;

        if (_store is null || IsBusy || !CanPinFolder() || node?.Folder is not { } folder)
        {
            return;
        }

        var alreadyFirst = string.Equals(
            FolderTree.TopLevelFolders.FirstOrDefault(),
            folder,
            StringComparison.OrdinalIgnoreCase);

        var wasManual = FolderTree.SortMode == FolderSortMode.Manual;

        FolderTree.PinToTop(folder);
        await SaveFolderOrderAsync();

        SetStatus(alreadyFirst && wasManual
            ? $"文件夹“{folder}”已经在最上面。"
            : $"已将文件夹“{folder}”置顶，其余文件夹顺序保持不变。");
    }

    /// <summary>Moves the selected library files into another library folder.</summary>
    [RelayCommand(CanExecute = nameof(CanUseLibrary))]
    private async Task MoveSelectedAsync()
    {
        var library = _currentLibrary;
        var store = _store;

        if (library is null || store is null || IsBusy)
        {
            return;
        }

        var items = Browse.SelectedItems;

        if (items.Count == 0)
        {
            SetStatus("请先选择要移动的媒体。");
            return;
        }

        var movable = items.Where(item => item.Record.LocationKind == MediaLocationKind.Library).ToList();

        if (movable.Count == 0)
        {
            _dialogs.ShowError("外部引用的文件保留在原位置，不能移动到资源库文件夹。", "移动到");
            return;
        }

        // The picker opens at the folder the files come from, so that the user starts where the files
        // are instead of at the top of the tree. The tree selection is not used for this: while
        // "全部媒体" or a search mixes folders it would open at the library root.
        var initialFolder = MoveToDialogViewModel.SourceFolder(
            movable.Select(item => item.Record).ToList(),
            Browse.PrimarySelected?.Record);

        var request = _dialogs.PickLibraryFolder(
            "移动到",
            await Task.Run(() => _libraryOrganizer.GetFolders(library)),
            initialFolder);

        if (request is null)
        {
            return;
        }

        var targetName = request.TargetFolder ?? "资源库根目录";
        var records = movable.Select(item => item.Record).ToList();

        // The preview may hold the file open; stop it before the file is moved.
        Preview.Stop();
        IsBusy = true;
        SetStatus($"正在移动到“{targetName}”…");
        ShowOperationProgress($"正在移动 0/{records.Count}", 0, records.Count);

        try
        {
            var progress = new DispatcherProgress<MediaOperationProgress>(
                update => ShowOperationProgress(
                    $"正在移动 {update.Completed}/{update.Total}",
                    update.Completed,
                    update.Total));

            var result = await _libraryOrganizer.MoveMediaAsync(
                library,
                store,
                records,
                request.TargetFolder,
                progress);

            await ReloadAllAsync(preserveSelection: false);

            var message = $"已移动 {result.MovedCount} 项到“{targetName}”。";

            if (result.SkippedCount > 0)
            {
                message += $"跳过 {result.SkippedCount} 项。";
            }

            if (result.FailedCount > 0)
            {
                message += $"失败 {result.FailedCount} 项。";
                _dialogs.ShowError(
                    "以下文件未能移动：\n" + string.Join('\n', result.Errors),
                    "移动到");
            }

            SetStatus(message);
        }
        catch (Exception exception) when (exception is ArgumentException
            or DirectoryNotFoundException
            or IOException
            or UnauthorizedAccessException)
        {
            SetStatus($"移动失败：{exception.Message}");
            _dialogs.ShowError($"移动失败：{exception.Message}", "移动到");
        }
        finally
        {
            ClearOperationProgress();
            IsBusy = false;
        }
    }

    /// <summary>
    /// Renames the selected library files. A single file keeps the typed name; two or more are
    /// renamed the way Windows Explorer renames a multi-selection: one name is asked for, the first
    /// file in display order gets it and the rest get "name (2)", "name (3)" …, each keeping its
    /// extension.
    /// </summary>
    [RelayCommand(CanExecute = nameof(CanUseLibrary))]
    private async Task RenameSelectedAsync()
    {
        var library = _currentLibrary;
        var store = _store;
        var items = Browse.SelectedItems;

        if (library is null || store is null || IsBusy)
        {
            return;
        }

        if (items.Count == 0)
        {
            SetStatus("请先选择要重命名的媒体。");
            return;
        }

        var renamable = items
            .Where(item => item.Record.LocationKind == MediaLocationKind.Library)
            .ToList();

        if (renamable.Count == 0)
        {
            _dialogs.ShowError("外部引用的文件保留在原位置，不能重命名。", "重命名文件");
            return;
        }

        if (renamable.Count == 1)
        {
            await RenameSingleAsync(library, store, renamable[0]);
            return;
        }

        await RenameBatchAsync(library, store, renamable);
    }

    /// <summary>Renames one library file to the typed name, keeping its extension.</summary>
    private async Task RenameSingleAsync(
        Library library,
        ILibraryStore store,
        MediaItemViewModel item)
    {
        if (!File.Exists(item.FilePath))
        {
            item.IsMissing = true;
            _dialogs.ShowError($"文件不存在：{item.FilePath}", "重命名文件");
            return;
        }

        var oldName = item.FileName;
        var oldPath = item.Record.StoredPath;
        var extension = Path.GetExtension(oldName);
        var label = extension.Length == 0
            ? "新文件名"
            : $"新文件名（扩展名 {extension} 保持不变）";

        var name = _dialogs.PromptText(
            "重命名文件",
            label,
            Path.GetFileNameWithoutExtension(oldName));

        if (name is null)
        {
            return;
        }

        // The preview may hold the file open; stop it before the file is renamed.
        Preview.Stop();
        IsBusy = true;
        SetStatus($"正在重命名“{oldName}”…");

        try
        {
            var renamedPath = await _libraryOrganizer.RenameMediaAsync(library, store, item.Record, name);

            if (string.Equals(renamedPath, oldPath, StringComparison.Ordinal))
            {
                SetStatus("文件名未改变。");
                return;
            }

            await ReloadAllAsync(preserveSelection: true);
            SetStatus($"已将“{oldName}”重命名为“{Path.GetFileName(renamedPath)}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException
            or IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            SetStatus($"重命名失败：{exception.Message}");
            _dialogs.ShowError($"重命名失败：{exception.Message}", "重命名文件");
        }
        finally
        {
            IsBusy = false;
        }
    }

    /// <summary>
    /// Renames several library files with one typed name. The first file in display order gets the
    /// name and the rest are numbered, so a search result or "全部媒体" is numbered exactly as it
    /// appears on screen.
    /// </summary>
    private async Task RenameBatchAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaItemViewModel> items)
    {
        var primary = Browse.PrimarySelected is { } selected && items.Contains(selected)
            ? selected
            : items[0];

        var hint =
            $"新文件名（{items.Count} 个文件将按当前顺序命名为“名称”“名称 (2)”“名称 (3)”…，扩展名各自保持不变）";

        var name = _dialogs.PromptText(
            "重命名文件",
            hint,
            Path.GetFileNameWithoutExtension(primary.FileName));

        if (name is null)
        {
            return;
        }

        // The preview may hold one of the files open; stop it before the files are renamed.
        Preview.Stop();
        IsBusy = true;
        SetStatus($"正在重命名 {items.Count} 项…");
        ShowOperationProgress($"正在重命名 0/{items.Count}", 0, items.Count);

        try
        {
            var progress = new DispatcherProgress<MediaOperationProgress>(
                update => ShowOperationProgress(
                    $"正在重命名 {update.Completed}/{update.Total}",
                    update.Completed,
                    update.Total));

            var result = await _libraryOrganizer.RenameMediaBatchAsync(
                library,
                store,
                items.Select(item => item.Record).ToList(),
                name,
                progress);

            await ReloadAllAsync(preserveSelection: true);

            var message = $"已重命名 {result.RenamedCount} 项。";

            if (result.SkippedCount > 0)
            {
                message += $"跳过 {result.SkippedCount} 项外部引用。";
            }

            if (result.FailedCount > 0)
            {
                message += $"失败 {result.FailedCount} 项。";
                _dialogs.ShowError(
                    "以下文件未能重命名：\n" + string.Join('\n', result.Errors),
                    "重命名文件");
            }

            SetStatus(message);
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException
            or IOException
            or UnauthorizedAccessException
            or NotSupportedException
            or DbException)
        {
            // A file may already have been renamed even though the batch reported an error; the
            // organizer restores what it can, but reloading keeps the browser in step with the disk.
            await ReloadAllAsync();
            SetStatus($"重命名失败：{exception.Message}");
            _dialogs.ShowError($"重命名失败：{exception.Message}", "重命名文件");
        }
        finally
        {
            ClearOperationProgress();
            IsBusy = false;
        }
    }

    [RelayCommand(CanExecute = nameof(CanUseLibrary))]
    private async Task RemoveSelectedAsync()
    {
        var library = _currentLibrary;
        var store = _store;

        if (library is null || store is null || IsBusy)
        {
            return;
        }

        var items = Browse.SelectedItems;

        if (items.Count == 0)
        {
            SetStatus("请先选择要移出的媒体。");
            return;
        }

        var confirmed = _dialogs.Confirm(
            $"确定要从资源库中移出 {items.Count} 项吗？\n库内文件会被移入回收站，外部引用文件只删除记录。",
            "移出资源库");

        if (!confirmed)
        {
            return;
        }

        var records = items.Select(item => item.Record).ToList();

        await RemoveRecordsAsync(records);
    }

    /// <summary>
    /// Moves the given media out of the library: library files go to the Recycle Bin, referenced files
    /// only lose their record. Shows the progress in the status bar and reloads the views afterwards.
    /// The caller has already confirmed the removal.
    /// </summary>
    private async Task RemoveRecordsAsync(IReadOnlyList<MediaRecord> records)
    {
        var library = _currentLibrary;
        var store = _store;

        if (library is null || store is null || records.Count == 0)
        {
            return;
        }

        IsBusy = true;
        SetStatus($"正在移出 {records.Count} 项…");
        ShowOperationProgress($"正在移出 0/{records.Count}", 0, records.Count);

        try
        {
            var progress = new DispatcherProgress<MediaOperationProgress>(
                update => ShowOperationProgress(
                    $"正在移出 {update.Completed}/{update.Total}",
                    update.Completed,
                    update.Total));

            var removal = await _libraryOrganizer.DeleteMediaFilesAsync(library, records, progress);
            var failures = removal.Failures;

            try
            {
                if (removal.RemovableIds.Count > 0)
                {
                    await store.RemoveMediaAsync(removal.RemovableIds);
                }
            }
            catch (Exception exception)
            {
                _dialogs.ShowError($"删除媒体记录失败：{exception.Message}", "移出资源库");
                return;
            }

            await ReloadAllAsync();

            if (failures.Count > 0)
            {
                _dialogs.ShowError(
                    "以下文件无法删除，已保留在资源库中：\n" + string.Join('\n', failures),
                    "移出资源库");
                SetStatus($"已移出 {removal.RemovableIds.Count} 项，{failures.Count} 项未能删除。");
            }
            else
            {
                SetStatus($"已移出 {removal.RemovableIds.Count} 项。");
            }
        }
        finally
        {
            ClearOperationProgress();
            IsBusy = false;
        }
    }

    /// <summary>
    /// Shows the duplicate window for the folder selected in the tree. The window scans by duration,
    /// lets the user compare the thumbnails and the videos, and returns the checked copies or one
    /// video to reveal in the browser.
    /// </summary>
    [RelayCommand(CanExecute = nameof(CanFindDuplicates))]
    private async Task FindDuplicatesAsync()
    {
        var library = _currentLibrary;
        var store = _store;
        var node = FolderTree.SelectedNode;

        if (library is null
            || store is null
            || IsBusy
            || node is not { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 })
        {
            return;
        }

        var folder = node.Folder;
        var preview = new PreviewViewModel(_services);
        DuplicateVideosDialogViewModel viewModel;

        try
        {
            viewModel = new DuplicateVideosDialogViewModel(
                library,
                folder,
                store,
                _duplicateScanService,
                _thumbnailService,
                preview,
                _libraryToken);
        }
        catch (Exception exception)
        {
            preview.Dispose();
            SetStatus($"无法打开查重窗口：{exception.Message}");
            return;
        }

        DuplicateDialogResult? result;
        SetStatus($"正在查找“{folder}”中疑似重复的视频…");

        try
        {
            result = _dialogs.ShowDuplicateVideosDialog(viewModel);
        }
        finally
        {
            // The window may have played a video: its player has to release the file before anything
            // is moved to the Recycle Bin, so it is disposed with the window.
            viewModel.Dispose();
        }

        if (result is null)
        {
            SetStatus("已关闭查重窗口。");
            return;
        }

        if (result.Reveal is { } reveal)
        {
            await RevealInBrowserAsync(reveal);
            return;
        }

        if (result.Remove.Count == 0)
        {
            return;
        }

        var confirmed = _dialogs.Confirm(
            $"确定要移出 {result.Remove.Count} 个视频吗？\n"
            + "库内文件会被移入回收站，外部引用只删除记录。\n"
            + "它们只是按时长判断的疑似重复项，请确认没有被误选的文件。",
            "移出疑似重复视频");

        if (confirmed)
        {
            await RemoveRecordsAsync(result.Remove);
        }
    }

    /// <summary>
    /// Shows a media item in the browser: switches the browser and the folder tree to the folder that
    /// holds it and selects the item there. Used by the folder link of the detail panel and by the
    /// "定位到浏览区" action of the duplicate window.
    /// </summary>
    internal async Task RevealInBrowserAsync(MediaRecord record)
    {
        ArgumentNullException.ThrowIfNull(record);

        var (kind, folder) = RevealRules.Target(record);

        var alreadyShown = FolderTree.SelectedKind == kind
            && string.Equals(FolderTree.SelectedFolder, folder, StringComparison.OrdinalIgnoreCase);

        if (!alreadyShown)
        {
            FolderTree.SelectFolder(kind, folder, notify: false, reveal: true);
            Browse.SetFolderFilter(kind, folder);

            // Switching the folder here bypasses the folder tree callback, so the duration walk has to
            // be pointed at the new folder explicitly; otherwise a browser sorted by duration keeps
            // reading the folder the user just left.
            ApplyMetadataIndexingScope();

            await Browse.ReloadAsync(preserveSelection: false);
        }

        if (Browse.SelectById(record.Id))
        {
            SetStatus(alreadyShown
                ? $"已在浏览区选中“{record.FileName}”。"
                : $"已跳转到“{RevealRules.FolderLabel(record)}”，并选中“{record.FileName}”。");
        }
        else
        {
            SetStatus($"浏览区里没有找到“{record.FileName}”，它可能已被移出。");
        }
    }

    [RelayCommand]
    private void OpenMedia(MediaItemViewModel? item)
    {
        item ??= Browse.PrimarySelected;

        if (item is null)
        {
            return;
        }

        if (!File.Exists(item.FilePath))
        {
            item.IsMissing = true;
            _dialogs.ShowError($"文件不存在：{item.FilePath}", "打开媒体");
            return;
        }

        try
        {
            Process.Start(new ProcessStartInfo(item.FilePath)
            {
                UseShellExecute = true
            });
        }
        catch (Exception exception)
        {
            _dialogs.ShowError($"无法打开文件：{exception.Message}", "打开媒体");
        }
    }

    /// <summary>
    /// Reloads the folder tree, tag list and browser of the current library. With
    /// <paramref name="reportProgress"/> the status bar follows the parts that can take a while on a
    /// large library: the folder walk, the media query and the missing-file check.
    /// </summary>
    internal async Task ReloadAllAsync(bool preserveSelection = true, bool reportProgress = false)
    {
        var store = _store;

        if (store is null)
        {
            return;
        }

        var generation = _storeGeneration;
        var token = _libraryToken;

        if (reportProgress)
        {
            ShowIndeterminateProgress("正在读取资源库文件夹…");
        }

        try
        {
            var folders = await store.GetFoldersAsync(token);
            var totalCount = await store.CountMediaAsync(new MediaQuery(), token);

            if (generation != _storeGeneration)
            {
                return;
            }

            // The folder walk is one directory listing per folder; on a slow disk it is measured in
            // hundreds of milliseconds and belongs off the UI thread, like every other disk access.
            var libraryFolders = await Task.Run(() => _libraryOrganizer.GetFolders(store.Library), token);

            if (generation != _storeGeneration)
            {
                return;
            }

            TotalMediaCount = totalCount;
            FolderTree.Load(folders, totalCount, libraryFolders);

            if (generation != _storeGeneration)
            {
                return;
            }

            Browse.SetFolderFilter(FolderTree.SelectedKind, FolderTree.SelectedFolder);

            if (reportProgress)
            {
                // The file check below replaces this with a number as soon as it knows one.
                ShowIndeterminateProgress("正在读取媒体…");
            }

            var tags = await store.GetTagsAsync(token);
            var tagGroups = await store.GetTagGroupsAsync(token);

            if (generation != _storeGeneration)
            {
                return;
            }

            TagManager.SetTags(tags, tagGroups);
            Browse.SetFilterTags(tags);
            Detail.SetLibraryTags(tags, tagGroups);

            await Browse.ReloadAsync(
                preserveSelection,
                missingProgress: reportProgress ? OnMissingFilesProgress : null);

            if (generation != _storeGeneration)
            {
                return;
            }

            OnPropertyChanged(nameof(IsLibraryEmpty));
        }
        catch (OperationCanceledException)
        {
            // The library was closed or switched.
        }
        catch (ObjectDisposedException)
        {
            // The library was closed while reloading.
        }
        catch (Exception exception)
        {
            StatusText = $"刷新失败：{exception.Message}";
        }
        finally
        {
            if (reportProgress)
            {
                ClearOperationProgress();
            }
        }
    }

    /// <summary>Reloads tags and their counts, then updates the filter list, cards and checklist.</summary>
    internal async Task RefreshTagsAsync()
    {
        var store = _store;

        if (store is null)
        {
            return;
        }

        try
        {
            var tags = await store.GetTagsAsync(_libraryToken);
            var tagGroups = await store.GetTagGroupsAsync(_libraryToken);
            var mediaTags = await store.GetAllMediaTagsAsync(_libraryToken);

            if (!ReferenceEquals(store, _store))
            {
                return;
            }

            TagManager.SetTags(tags, tagGroups);
            Browse.ApplyMediaTags(mediaTags);
            Browse.SetFilterTags(tags);
            Detail.SetLibraryTags(tags, tagGroups);
            OnPropertyChanged(nameof(IsLibraryEmpty));
        }
        catch (OperationCanceledException)
        {
            // The library changed.
        }
        catch (Exception exception)
        {
            StatusText = $"刷新标签失败：{exception.Message}";
        }
    }

    internal void SetStatus(string message) => StatusText = message;

    internal void ShowErrorDialog(string message) => _dialogs.ShowError(message);

    /// <summary>Writes the current application settings after the window saved its layout.</summary>
    internal void PersistSettings() => SaveSettingsSafely();

    private async Task<bool> OpenLibraryCoreAsync(string path, bool showErrors)
    {
        if (string.IsNullOrWhiteSpace(path) || IsBusy)
        {
            return false;
        }

        IsBusy = true;
        StatusText = "正在打开资源库…";

        Library library;
        ILibraryStore store;

        try
        {
            library = await _libraryService.OpenAsync(path);
            store = await _libraryService.OpenStoreAsync(library);
        }
        catch (Exception exception) when (exception is DirectoryNotFoundException
            or InvalidOperationException
            or IOException
            or UnauthorizedAccessException
            or ArgumentException)
        {
            IsBusy = false;
            StatusText = exception.Message;

            if (showErrors)
            {
                _dialogs.ShowError(exception.Message, "打开资源库");
            }

            return false;
        }
        catch (Exception exception)
        {
            IsBusy = false;
            StatusText = $"无法打开资源库：{exception.Message}";

            if (showErrors)
            {
                _dialogs.ShowError($"无法打开资源库：{exception.Message}", "打开资源库");
            }

            return false;
        }

        CloseCurrentLibrary();

        _currentLibrary = library;
        _store = store;
        _storeGeneration++;
        _libraryCancellation = new CancellationTokenSource();
        _libraryToken = _libraryCancellation.Token;

        // Progress markers of the selected video are stored in the database of the open library.
        Preview.AttachStore(store);

        HasLibrary = true;
        LibraryDisplayName = library.Name;
        WindowTitle = $"FrameShelf — {library.Name}";
        TotalMediaCount = 0;

        _settings.AddRecentLibrary(library);
        SaveSettingsSafely();
        RefreshRecentLibraries();

        // A cache left over from an earlier session may be larger than the current limit; trimming it
        // runs in the background so that opening the library does not wait for the directory scan.
        _ = _thumbnailService.EnsureCacheWithinLimitAsync(library);

        Browse.Attach(store, _libraryToken);

        // The duration walk itself starts when the browser is sorted by duration; opening the
        // library only makes the indexer ready, so browsing does not read video headers.
        StartMetadataIndexing(library, store);
        ApplyMetadataIndexingScope();

        // The order of the top-level folders belongs to the library; it is applied before the first
        // load so the tree opens with the order the user left it in.
        await RestoreFolderOrderAsync(store);

        try
        {
            await ReloadAllAsync(preserveSelection: false, reportProgress: true);
        }
        catch (Exception exception)
        {
            StatusText = $"读取资源库失败：{exception.Message}";
        }

        IsBusy = false;

        if (HasLibrary)
        {
            StatusText = $"已打开资源库“{library.Name}”。";
        }

        return true;
    }

    private void CloseCurrentLibrary()
    {
        _libraryCancellation?.Cancel();
        _libraryCancellation?.Dispose();
        _libraryCancellation = null;
        _libraryToken = CancellationToken.None;

        StopMetadataIndexing();
        Browse.Detach();

        // Resetting the tree must not write its now empty state over the order stored in the library
        // that is being closed.
        _isRestoringFolderOrder = true;

        try
        {
            FolderTree.Reset();
        }
        finally
        {
            _isRestoringFolderOrder = false;
        }

        TagManager.Reset();
        Detail.Reset();
        Preview.AttachStore(null);
        Preview.Stop();
        _thumbnailLoader.Reset();

        var previousStore = _store;
        _store = null;
        _storeGeneration++;
        _currentLibrary = null;

        try
        {
            previousStore?.Dispose();
        }
        catch (Exception)
        {
            // Disposing the store is best effort.
        }

        HasLibrary = false;
        LibraryDisplayName = "未打开资源库";
        WindowTitle = "FrameShelf";
        TotalMediaCount = 0;
        ImportStatusText = string.Empty;
        ClearOperationProgress();
    }

    private void OnFolderSelected(MediaLocationKind? locationKind, string? folder)
    {
        Browse.SetFolderFilter(locationKind, folder);
        ApplyMetadataIndexingScope();
    }

    /// <summary>Selects the folder that contained a deleted folder, or the root for a top-level folder.</summary>
    private void SelectParentFolder(string folder)
    {
        var parent = Path.GetDirectoryName(folder);

        if (string.IsNullOrEmpty(parent))
        {
            FolderTree.SelectRoot();
        }
        else
        {
            FolderTree.SelectLibraryFolder(parent);
        }
    }

    private void OnBrowseSelectionChanged(object? sender, EventArgs e)
    {
        var selected = Browse.SelectedItems;
        Detail.UpdateSelection(selected, Browse.PrimarySelected);
        Preview.Show(_currentLibrary, Browse.PrimarySelected?.Record);
    }

    private void OnBrowseOpenRequested(object? sender, MediaItemViewModel item) =>
        OpenMediaCommand.Execute(item);

    private void OnBrowseRemoveRequested(object? sender, EventArgs e) =>
        RemoveSelectedCommand.Execute(null);

    private void OnBrowseMoveRequested(object? sender, EventArgs e) =>
        MoveSelectedCommand.Execute(null);

    private void OnBrowseRenameRequested(object? sender, EventArgs e) =>
        RenameSelectedCommand.Execute(null);

    /// <summary>
    /// Opens the import dialog with the dropped files and folders already in its source list, so the
    /// user picks copy, move or reference there. The target folder stays the one selected in the tree.
    /// </summary>
    private void OnBrowseImportRequested(object? sender, IReadOnlyList<string> droppedPaths)
    {
        if (IsBusy)
        {
            SetStatus("上一个操作还在进行，请稍后再把文件拖进来。");
            return;
        }

        _ = ShowImportDialogAsync(droppedPaths);
    }

    private void OnImportProgress(ImportProgress progress)
    {
        ImportStatusText = progress.TotalFiles > 0
            ? $"导入 {progress.ProcessedFiles}/{progress.TotalFiles}"
            : "正在导入…";
    }

    /// <summary>Starts reading the durations of a library in the background.</summary>
    private void StartMetadataIndexing(Library library, ILibraryStore store)
    {
        StopMetadataIndexing();

        var indexer = new MetadataIndexer(library, store, _metadataService);
        indexer.Progressed += OnMetadataIndexProgress;
        indexer.Finished += OnMetadataIndexFinished;
        _metadataIndexer = indexer;
    }

    /// <summary>
    /// Points the background duration extraction at the folder selected in the tree, but only while
    /// the browser is sorted by duration. "全部媒体" and the "外部引用" total are aggregates, not
    /// folders, so no file is read while one of them is shown either.
    /// </summary>
    private void ApplyMetadataIndexingScope()
    {
        var indexer = _metadataIndexer;

        if (indexer is null)
        {
            return;
        }

        // Choosing the duration sort is what starts (or resumes) the walk; opening a folder,
        // importing or refreshing in any other order must not keep the disk busy, so leaving that
        // sort stops whatever is left. An aggregate node has no folder to read either.
        var scope = MetadataIndexRules.ResolveScope(
            Browse.SelectedSort.Field,
            FolderTree.SelectedKind,
            FolderTree.SelectedFolder);

        if (scope is not { } target)
        {
            StopMetadataWalk();

            // Without a folder there is nothing to read, so the order stays the one built from the
            // durations that happen to be known. Say so instead of leaving the list looking silently
            // unsorted.
            if (Browse.SelectedSort.Field == MediaSortField.Duration)
            {
                SetStatus("「全部媒体」这类汇总视图不读取时长：请在左侧选中一个文件夹，读完后按时长排序。");
            }

            return;
        }

        var sameScope = _metadataScope is { } current
            && current.Kind == target.Kind
            && string.Equals(current.Folder, target.Folder, StringComparison.OrdinalIgnoreCase);

        if (!sameScope)
        {
            // The numbers of the previous folder describe media that is no longer on screen.
            _metadataScope = target;
            ResetMetadataIndexProgress();
        }

        indexer.Request(new MediaQuery
        {
            LocationKind = target.Kind,
            Folder = target.Folder,
            // The tree shows the media stored directly in the folder, not the subfolders.
            IncludeSubfolders = false
        });
    }

    /// <summary>
    /// Stops the walk and forgets the folder it was reading. The durations that were found stay in
    /// the database; a later duration sort picks the rest up again.
    /// </summary>
    private void StopMetadataWalk()
    {
        _metadataIndexer?.Stop();
        _metadataScope = null;
        ResetMetadataIndexProgress();
    }

    private void StopMetadataIndexing()
    {
        var indexer = _metadataIndexer;
        _metadataIndexer = null;
        _metadataScope = null;
        ResetMetadataIndexProgress();

        if (indexer is null)
        {
            return;
        }

        indexer.Progressed -= OnMetadataIndexProgress;
        indexer.Finished -= OnMetadataIndexFinished;
        indexer.Dispose();
    }

    private void OnBrowsePropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(BrowseViewModel.SelectedSort))
        {
            // Choosing the duration sort starts measuring the folder on screen; any other sort stops it.
            ApplyMetadataIndexingScope();
        }
    }

    private void OnMetadataIndexProgress(object? sender, MetadataIndexProgress progress)
    {
        // A progress event can still be in flight when the sort changed or the folder was left; the
        // bar only ever describes the walk that the current view is waiting for.
        if (_metadataScope is null || Browse.SelectedSort.Field != MediaSortField.Duration)
        {
            return;
        }

        MetadataIndexText = $"正在读取视频时长 {progress.Completed}/{progress.Total}";
        MetadataIndexPercent = progress.Total > 0
            ? Math.Clamp(progress.Completed * 100d / progress.Total, 0, 100)
            : 0;
    }

    private void OnMetadataIndexFinished(object? sender, MetadataIndexProgress progress)
    {
        var measured = _metadataScope;
        ResetMetadataIndexProgress();

        // Only the folder that was just measured can change its order, and only when durations were
        // actually found: a walk that measured nothing leaves the order on screen correct as it is.
        if (measured is not { } scope
            || progress.Indexed == 0
            || Browse.SelectedSort.Field != MediaSortField.Duration
            || FolderTree.SelectedKind != scope.Kind
            || !string.Equals(FolderTree.SelectedFolder, scope.Folder, StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        // Every video of the folder is measured, so this is the one and only re-sort that shows the
        // final order. Re-sorting while the durations are still arriving would replace the whole
        // list a dozen times and move items around underneath the user.
        _ = Browse.ReloadAsync(preserveSelection: true, keepScrollPosition: true);
        SetStatus($"已读取 {progress.Indexed} 个视频的时长，并按完整时长重新排序。");
    }

    private void ResetMetadataIndexProgress()
    {
        MetadataIndexText = string.Empty;
        MetadataIndexPercent = 0;
    }

    /// <summary>Shows a progress with a known end in the status bar for the running operation.</summary>
    private void ShowOperationProgress(string text, int completed, int total)
    {
        _operationProgress = new StatusProgress(text, Percent(completed, total));
        NotifyStatusProgressChanged();
    }

    /// <summary>Shows a progress without a known end, e.g. while a folder tree is walked.</summary>
    private void ShowIndeterminateProgress(string text)
    {
        _operationProgress = new StatusProgress(text, 0, IsIndeterminate: true);
        NotifyStatusProgressChanged();
    }

    /// <summary>Hides the operation progress; a duration walk that was hidden by it shows again.</summary>
    private void ClearOperationProgress()
    {
        if (_operationProgress is null)
        {
            return;
        }

        _operationProgress = null;
        NotifyStatusProgressChanged();
    }

    private void NotifyStatusProgressChanged()
    {
        OnPropertyChanged(nameof(StatusProgressText));
        OnPropertyChanged(nameof(StatusProgressPercent));
        OnPropertyChanged(nameof(StatusProgressIsIndeterminate));
        OnPropertyChanged(nameof(HasStatusProgress));
    }

    private static double Percent(int completed, int total) =>
        total > 0 ? Math.Clamp(completed * 100d / total, 0, 100) : 0;

    /// <summary>Progress of the files the browser is still asking about, reported while it checks them.</summary>
    private void OnMissingFilesProgress(int completed, int total)
    {
        if (total <= 0)
        {
            return;
        }

        ShowOperationProgress($"正在检查文件 {completed}/{total}", completed, total);
    }

    private void RefreshRecentLibraries()
    {
        RecentLibraries.Clear();

        foreach (var recent in _settings.Current.RecentLibraries)
        {
            RecentLibraries.Add(recent);
        }

        HasRecentLibraries = RecentLibraries.Count > 0;
    }

    private void SaveSettingsSafely()
    {
        try
        {
            _settings.Save();
        }
        catch (Exception)
        {
            // Preferences are best effort; the current session keeps working.
        }
    }

    private static string? GetLibraryArgument(string[]? args)
    {
        if (args is null)
        {
            return null;
        }

        for (var index = 0; index < args.Length; index++)
        {
            var argument = args[index];

            if (string.Equals(argument, "--library", StringComparison.OrdinalIgnoreCase)
                && index + 1 < args.Length)
            {
                return args[index + 1];
            }

            if (argument.StartsWith("--library=", StringComparison.OrdinalIgnoreCase))
            {
                return argument["--library=".Length..];
            }
        }

        return null;
    }

    /// <summary>
    /// Returns the path of the most recently used library when it still exists; stale entries are forgotten.
    /// </summary>
    private string? GetMostRecentLibraryPath()
    {
        var recent = _settings.Current.RecentLibraries.FirstOrDefault();

        if (recent is null || string.IsNullOrWhiteSpace(recent.Path))
        {
            return null;
        }

        if (_libraryService.IsLibrary(recent.Path))
        {
            return recent.Path;
        }

        _settings.RemoveRecentLibrary(recent.Path);
        SaveSettingsSafely();
        RefreshRecentLibraries();
        return null;
    }

    private bool CanUseLibrary() => HasLibrary;

    /// <summary>
    /// Only a real folder inside the library can be scanned: "全部媒体" and "外部引用" are
    /// aggregates without a folder of their own, so there is nothing to read for them.
    /// </summary>
    private bool CanFindDuplicates() =>
        HasLibrary
        && !IsBusy
        && FolderTree.SelectedNode is { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 };

    /// <summary>Only a real folder inside the library can be deleted, not the root or "外部引用".</summary>
    private bool CanDeleteFolder() =>
        HasLibrary
        && FolderTree.SelectedNode is { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 };

    /// <summary>Only a real folder inside the library can be renamed, not the root or "外部引用".</summary>
    private bool CanRenameFolder() => CanDeleteFolder();

    /// <summary>
    /// Only a folder directly below the library root can be pinned; the manual order does not apply
    /// to subfolders, the "全部媒体" node or the referenced folders.
    /// </summary>
    private bool CanPinFolder() =>
        HasLibrary
        && FolderTree.SelectedNode is { } node
        && FolderTreeRules.IsTopLevelLibraryFolder(node);

    /// <summary>Reads the folder order of the library and applies it to the tree.</summary>
    private async Task RestoreFolderOrderAsync(ILibraryStore store)
    {
        try
        {
            var state = await store.GetFolderOrderAsync(_libraryToken);

            _isRestoringFolderOrder = true;

            try
            {
                FolderTree.RestoreOrder(state);
            }
            finally
            {
                _isRestoringFolderOrder = false;
            }
        }
        catch (OperationCanceledException)
        {
            // The library was closed while opening it.
        }
        catch (ObjectDisposedException)
        {
            // The library was closed while opening it.
        }
        catch (Exception exception)
        {
            StatusText = $"读取文件夹顺序失败：{exception.Message}";
        }
    }

    /// <summary>Writes the folder sort mode and the manual order of the top-level folders to the library.</summary>
    private async Task SaveFolderOrderAsync()
    {
        var store = _store;

        if (store is null || _isRestoringFolderOrder)
        {
            return;
        }

        var state = new FolderOrderState(FolderTree.SortMode, FolderTree.ManualOrder);

        try
        {
            await store.SaveFolderOrderAsync(state, _libraryToken);
        }
        catch (OperationCanceledException)
        {
            // The library was closed while saving.
        }
        catch (ObjectDisposedException)
        {
            // The library was closed while saving.
        }
        catch (Exception exception)
        {
            StatusText = $"保存文件夹顺序失败：{exception.Message}";
        }
    }

    partial void OnHasLibraryChanged(bool value)
    {
        OnPropertyChanged(nameof(IsLibraryEmpty));
        ImportCommand.NotifyCanExecuteChanged();
        RefreshCommand.NotifyCanExecuteChanged();
        CreateFolderCommand.NotifyCanExecuteChanged();
        DeleteFolderCommand.NotifyCanExecuteChanged();
        RenameFolderCommand.NotifyCanExecuteChanged();
        PinFolderCommand.NotifyCanExecuteChanged();
        MoveSelectedCommand.NotifyCanExecuteChanged();
        RenameSelectedCommand.NotifyCanExecuteChanged();
        RemoveSelectedCommand.NotifyCanExecuteChanged();
        FindDuplicatesCommand.NotifyCanExecuteChanged();
    }

    partial void OnIsBusyChanged(bool value) => FindDuplicatesCommand.NotifyCanExecuteChanged();

    partial void OnTotalMediaCountChanged(int value) =>
        OnPropertyChanged(nameof(IsLibraryEmpty));

    partial void OnMetadataIndexTextChanged(string value) => NotifyStatusProgressChanged();

    partial void OnMetadataIndexPercentChanged(double value) => NotifyStatusProgressChanged();

    /// <summary>One progress report shown in the status bar.</summary>
    private readonly record struct StatusProgress(string Text, double Percent, bool IsIndeterminate = false);
}
