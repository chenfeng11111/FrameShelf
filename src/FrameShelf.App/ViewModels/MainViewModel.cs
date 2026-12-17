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
/// 主窗口视图模型：资源库生命周期、布局偏好，以及文件夹树、浏览区、标签管理器、预览面板和详情面板的编排。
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
    /// 正在进行时长提取所针对的文件夹；没有正在读取的内容时为 null。仅当该文件夹的遍历结束时才会对浏览区重新排序。
    /// </summary>
    private (MediaLocationKind Kind, string Folder)? _metadataScope;

    private CancellationTokenSource? _libraryCancellation;
    private CancellationToken _libraryToken;
    private int _storeGeneration;

    /// <summary>
    /// 为 true 表示正在应用资源库中记录的文件夹顺序，以免恢复顺序时立刻又把它写回。
    /// </summary>
    private bool _isRestoringFolderOrder;

    /// <summary>使用组合根提供的服务创建主视图模型。</summary>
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
        Detail.MetadataResolved += (mediaId, metadata) =>
            Preview.UpdateDurationFromMetadata(mediaId, metadata);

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
                // 用户选择了按名称排序或手动排序：记录该选择，供下次会话使用。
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

            // 「清除筛选」会返回「全部媒体」，而不经过文件夹树的回调。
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

    /// <summary>窗口用于恢复和保存布局的应用程序设置。</summary>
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
    /// 正在执行的显式操作的进度——移动、移出、删除文件夹或读取资源库——没有操作执行时为 null。
    /// 它在状态栏中优先于时长遍历：用户等待某个命令结束时，看到的正是自己请求的进度。
    /// </summary>
    private StatusProgress? _operationProgress;

    /// <summary>后台时长提取的进度，没有任务运行时为空。</summary>
    [ObservableProperty]
    private string _metadataIndexText = string.Empty;

    /// <summary>
    /// 后台时长提取的进度百分比。它只描述这次遍历；遍历结束后浏览区才会重新排序一次。
    /// </summary>
    [ObservableProperty]
    private double _metadataIndexPercent;

    [ObservableProperty]
    private bool _hasRecentLibraries;

    /// <summary>状态栏中显示的进度文本，没有任务运行时为空。</summary>
    public string StatusProgressText => _operationProgress?.Text ?? MetadataIndexText;

    /// <summary>状态栏中显示的进度百分比。</summary>
    public double StatusProgressPercent => _operationProgress?.Percent ?? MetadataIndexPercent;

    /// <summary>为 true 表示状态栏中的进度没有可推进的终点。</summary>
    public bool StatusProgressIsIndeterminate => _operationProgress?.IsIndeterminate ?? false;

    /// <summary>为 true 表示状态栏正在显示进度条及其文本。</summary>
    public bool HasStatusProgress => StatusProgressText.Length > 0;

    public string? CurrentLibraryPath => _currentLibrary?.RootPath;

    /// <summary>为 true 表示资源库已打开但其中没有任何媒体。</summary>
    public bool IsLibraryEmpty => HasLibrary && TotalMediaCount == 0;

    internal ILibraryStore? Store => _store;

    internal IDialogService Dialogs => _dialogs;

    internal CancellationToken LibraryToken => _libraryToken;

    /// <summary>
    /// 应用命令行参数。没有 <c>--library</c> 时打开最近使用过的资源库。此方法不会抛出异常；失败会在状态栏中报告。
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

    /// <summary>窗口关闭时取消挂起的工作并释放已打开的存储。</summary>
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
            // 关闭过程尽力而为。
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
    /// 为当前资源库打开导入弹窗，并在用户完成导入后刷新各视图。<paramref name="initialSources"/> 是拖放到浏览区的
    /// 文件和文件夹：它们已经在该弹窗的源列表中，而导入模式及其他选项仍由用户选择。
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

            // 新导入的视频还没有时长；如果当前排序方式是按时长，会在这里把它们纳入计算。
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
        // 正在进行的移动、移出或文件夹删除已经在对资源库进行改写；此时在它下面重新加载会显示半完成的状态，
        // 并争抢状态栏进度。
        if (IsBusy)
        {
            return;
        }

        // 显式刷新正是重新向磁盘确认文件是否仍存在的时机。
        Browse.ClearFileVerification();
        await ReloadAllAsync(reportProgress: true);
        ApplyMetadataIndexingScope();
        SetStatus("已刷新。");
    }

    /// <summary>在选中的资源库文件夹下创建子文件夹；未选中时在资源库根目录下创建。</summary>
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

    /// <summary>重命名选中的资源库文件夹，并保持其中媒体的登记记录不变。</summary>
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

        // 预览可能正占用某个文件；在重命名文件夹之前先停止预览。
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

            // 被重命名的顶层文件夹保持通过「置顶」获得的位置；记录中的名称会在文件夹树重建之前更新，
            // 这样重新加载时就能显示该位置。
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
            // 即使记录未能更新，文件夹也可能已经被重命名；整理器会把它恢复，但无论哪种情况，刷新都能
            // 让文件夹树和浏览区保持一致。
            await ReloadAllAsync();
            SetStatus($"重命名文件夹失败：{exception.Message}");
            _dialogs.ShowError($"重命名文件夹失败：{exception.Message}", "重命名文件夹");
        }
        finally
        {
            IsBusy = false;
        }
    }

    /// <summary>删除选中的资源库文件夹及其中的全部内容。</summary>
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

        // 被手动移出资源库的文件夹在磁盘上已没有文件，此时删除只会移除记录，确认提示中已说明这一点。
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

        // 预览可能正占用某个文件；在删除文件夹之前先停止预览。
        Preview.Stop();
        IsBusy = true;
        SetStatus($"正在删除文件夹“{folder}”…");

        // 整个目录在一次调用中移入回收站，因此没有逐个文件推进进度条的步骤；其中包含多少项媒体，
        // 就是关于它大小的全部说明。
        ShowIndeterminateProgress($"正在删除文件夹“{folder}”（{node.RecursiveCount} 项媒体）…");

        try
        {
            var removedCount = await _libraryOrganizer.DeleteFolderAsync(library, store, folder);

            await ReloadAllAsync(preserveSelection: false);
            SelectParentFolder(folder);

            // 已删除的文件夹不应继续占用记录的手动顺序中的位置。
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
            // 即使记录未能移除，文件也可能已经从磁盘上消失；刷新各视图。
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
    /// 把选中的顶层文件夹移到文件夹树的最上面，并把文件夹树切换为手动顺序，该顺序会记录在资源库中。
    /// 其他文件夹的顺序保持不变。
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

    /// <summary>把选中的资源库文件移动到另一个资源库文件夹中。</summary>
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

        // 选择框会打开在文件所在的文件夹，让用户从文件所在位置开始，而不是从文件夹树的顶部。
        // 这里不使用文件夹树的选中项：当「全部媒体」或搜索结果混合了多个文件夹时，它会打开在资源库根目录。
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

        // 预览可能正占用该文件，在移动文件之前先停止预览。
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
    /// 重命名选中的资源库文件。单个文件直接使用所输入的名称；两个及以上文件按 Windows 资源管理器重命名多选的方式处理：
    /// 只询问一次名称，文件按显示顺序获得「名称 (1)」「名称 (2)」…，并各自保留其扩展名。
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

    /// <summary>把某个资源库文件重命名为所输入的名称，并保留其扩展名。</summary>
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

        // 预览可能正占用该文件，在重命名文件之前先停止预览。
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
    /// 用一个输入的名称重命名多个资源库文件。编号遵循文件的显示顺序，因此搜索结果或「全部媒体」中的编号
    /// 与屏幕上看到的完全一致。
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
            $"新文件名（{items.Count} 个文件将按当前顺序命名为“名称 (1)”“名称 (2)”“名称 (3)”…，扩展名各自保持不变）";

        var name = _dialogs.PromptText(
            "重命名文件",
            hint,
            Path.GetFileNameWithoutExtension(primary.FileName));

        if (name is null)
        {
            return;
        }

        // 预览可能正占用其中一个文件，在重命名文件之前先停止预览。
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
            // 即使批量操作报告了错误，文件也可能已经被重命名；整理器会尽可能恢复，但重新加载能让
            // 浏览区与磁盘保持一致。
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
    /// 把给定的媒体移出资源库：库内文件移入回收站，外部引用的文件仅删除记录。在状态栏中显示进度，
    /// 并在之后刷新各视图。调用方已确认移出操作。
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
    /// 为文件夹树中选中的文件夹显示查重窗口。窗口按时长扫描，让用户比较缩略图和视频，并返回勾选的副本，
    /// 或返回一个要在浏览区中定位的视频。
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
        preview.AttachStore(store);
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
                _libraryToken,
                _settings);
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
            // 窗口可能播放过视频：播放器必须先释放文件，才能把任何内容移入回收站，因此它随窗口一起释放。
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
    /// 在浏览区中显示一个媒体项：把浏览区和文件夹树切换到包含它的文件夹，并在那里选中它。供详情面板的
    /// 文件夹链接和查重窗口的「定位到浏览区」操作使用。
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

            // 这里切换文件夹绕过了文件夹树的回调，因此必须显式把时长遍历指向新文件夹；
            // 否则按长排序的浏览区会继续读取用户刚刚离开的文件夹。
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
    /// 重新加载当前资源库的文件夹树、标签列表和浏览区。指定 <paramref name="reportProgress"/> 时，
    /// 状态栏会跟随在大型资源库中可能耗时的部分：文件夹遍历、媒体查询和文件缺失检查。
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

            // 文件夹遍历相当于对每个文件夹做一次目录列举；在慢速磁盘上它需要数百毫秒，
            // 应该和其他所有磁盘访问一样放到 UI 线程之外。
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
                // 下面的文件检查一旦得到数量，就会替换掉这段文字。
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
            // 资源库已关闭或已切换。
        }
        catch (ObjectDisposedException)
        {
            // 重新加载期间资源库已关闭。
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

    /// <summary>重新加载标签及其计数，然后更新筛选列表、卡片和清单。</summary>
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
            // 资源库已变更。
        }
        catch (Exception exception)
        {
            StatusText = $"刷新标签失败：{exception.Message}";
        }
    }

    internal void SetStatus(string message) => StatusText = message;

    internal void ShowErrorDialog(string message) => _dialogs.ShowError(message);

    /// <summary>在窗口保存其布局之后写入当前的应用程序设置。</summary>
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

        // 所选视频的进度标记保存在已打开资源库的数据库中。
        Preview.AttachStore(store);

        HasLibrary = true;
        LibraryDisplayName = library.Name;
        WindowTitle = $"FrameShelf — {library.Name}";
        TotalMediaCount = 0;

        _settings.AddRecentLibrary(library);
        SaveSettingsSafely();
        RefreshRecentLibraries();

        // 上次会话遗留的缓存可能大于当前上限；清理在后台进行，因此打开资源库时不必等待目录扫描。
        _ = _thumbnailService.EnsureCacheWithinLimitAsync(library);

        Browse.Attach(store, _libraryToken);

        // 时长遍历本身只有在浏览区按时长排序时才开始；打开资源库只是让索引器就绪，
        // 因此浏览时不会读取视频文件头。
        StartMetadataIndexing(library, store);
        ApplyMetadataIndexingScope();

        // 顶层文件夹的顺序属于资源库；它在首次加载之前就被应用，因此文件夹树打开时就是用户上次离开时的顺序。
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

        // 重置文件夹树时不得把当前的空状态写回正在关闭的资源库中记录的顺序。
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
            // 释放存储尽力而为。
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

    /// <summary>选中包含已删除文件夹的那个文件夹；对于顶层文件夹则选中根目录。</summary>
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
    /// 打开导入弹窗，并把拖放的文件和文件夹预先放入其源列表，用户在那里选择复制、移动或引用。
    /// 目标文件夹仍为文件夹树中选中的那个。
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

    /// <summary>在后台开始读取某个资源库中视频的时长。</summary>
    private void StartMetadataIndexing(Library library, ILibraryStore store)
    {
        StopMetadataIndexing();

        var indexer = new MetadataIndexer(
            library,
            store,
            _metadataService,
            _services.PlaybackCoordinator);
        indexer.Progressed += OnMetadataIndexProgress;
        indexer.Finished += OnMetadataIndexFinished;
        _metadataIndexer = indexer;
    }

    /// <summary>
    /// 把后台时长提取指向文件夹树中选中的文件夹，但仅在浏览区按时长排序时执行。「全部媒体」和「外部引用」
    /// 是汇总视图而不是文件夹，因此显示其中之一时也不会读取任何文件。
    /// </summary>
    private void ApplyMetadataIndexingScope()
    {
        var indexer = _metadataIndexer;

        if (indexer is null)
        {
            return;
        }

        // 选择时长排序才会开始（或继续）遍历；以其他顺序打开文件夹、导入或刷新都不得让磁盘持续忙碌，
        // 因此一旦离开该排序，就会停止剩下的遍历。汇总节点也没有可读取的文件夹。
        var scope = MetadataIndexRules.ResolveScope(
            Browse.SelectedSort.Field,
            FolderTree.SelectedKind,
            FolderTree.SelectedFolder);

        if (scope is not { } target)
        {
            StopMetadataWalk();

            // 没有文件夹就没有可读取的内容，因此顺序保持为由已知时长构建的那一个。此时应明确告知用户，
            // 而不是让列表看起来像是静默地没有排序。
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
            // 上一个文件夹的数值描述的是已经不在屏幕上的媒体。
            _metadataScope = target;
            ResetMetadataIndexProgress();
        }

        indexer.Request(new MediaQuery
        {
            LocationKind = target.Kind,
            Folder = target.Folder,
            // 文件夹树显示的是直接存放在该文件夹中的媒体，不包括子文件夹。
            IncludeSubfolders = false
        });
    }

    /// <summary>
    /// 停止遍历并忘记它正在读取的文件夹。已找到的时长会保留在数据库中；之后再按时长排序时会继续读取剩下的部分。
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
            // 选择时长排序会开始测量屏幕上的文件夹；其他任何排序都会停止测量。
            ApplyMetadataIndexingScope();
        }
    }

    private void OnMetadataIndexProgress(object? sender, MetadataIndexProgress progress)
    {
        // 排序改变或已离开该文件夹时，仍可能有进度事件在途；进度条只描述当前视图正在等待的那次遍历。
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

        // 只有刚刚测量完的文件夹才能改变其顺序，并且只有确实找到了时长时才行：一次没有测量到任何内容的
        // 遍历会让屏幕上的顺序保持原样。
        if (measured is not { } scope
            || progress.Indexed == 0
            || Browse.SelectedSort.Field != MediaSortField.Duration
            || FolderTree.SelectedKind != scope.Kind
            || !string.Equals(FolderTree.SelectedFolder, scope.Folder, StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        // 该文件夹中的每个视频都会被测量，因此这是唯一一次能显示最终顺序的重新排序。在时长仍在陆续到达时
        // 重新排序，会让整个列表被替换十几次，并在用户眼前移动条目。
        _ = Browse.ReloadAsync(preserveSelection: true, keepScrollPosition: true);
        SetStatus($"已读取 {progress.Indexed} 个视频的时长，并按完整时长重新排序。");
    }

    private void ResetMetadataIndexProgress()
    {
        MetadataIndexText = string.Empty;
        MetadataIndexPercent = 0;
    }

    /// <summary>在状态栏中为正在进行的操作显示有确定终点的进度。</summary>
    private void ShowOperationProgress(string text, int completed, int total)
    {
        _operationProgress = new StatusProgress(text, Percent(completed, total));
        NotifyStatusProgressChanged();
    }

    /// <summary>显示没有确定终点的进度，例如遍历文件夹树时。</summary>
    private void ShowIndeterminateProgress(string text)
    {
        _operationProgress = new StatusProgress(text, 0, IsIndeterminate: true);
        NotifyStatusProgressChanged();
    }

    /// <summary>隐藏操作进度；被它遮住的时长遍历会重新显示。</summary>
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

    /// <summary>浏览区仍在查询的文件进度，在检查这些文件的过程中报告。</summary>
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
            // 偏好设置尽力而为；当前会话继续正常工作。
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
    /// 返回最近使用过的资源库的路径（前提是它仍然存在）；过期的条目会被清除。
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
    /// 只有资源库中的真实文件夹才能被扫描：「全部媒体」和「外部引用」是没有自身文件夹的汇总视图，
    /// 因此对它们没有可读取的内容。
    /// </summary>
    private bool CanFindDuplicates() =>
        HasLibrary
        && !IsBusy
        && FolderTree.SelectedNode is { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 };

    /// <summary>只有资源库中的真实文件夹才能被删除，根目录或「外部引用」不可以。</summary>
    private bool CanDeleteFolder() =>
        HasLibrary
        && FolderTree.SelectedNode is { LocationKind: MediaLocationKind.Library, Folder.Length: > 0 };

    /// <summary>只有资源库中的真实文件夹才能被重命名，根目录或「外部引用」不可以。</summary>
    private bool CanRenameFolder() => CanDeleteFolder();

    /// <summary>
    /// 只有资源库根目录下直接的文件夹才能被置顶；手动顺序不适用于子文件夹、「全部媒体」节点和引用的文件夹。
    /// </summary>
    private bool CanPinFolder() =>
        HasLibrary
        && FolderTree.SelectedNode is { } node
        && FolderTreeRules.IsTopLevelLibraryFolder(node);

    /// <summary>读取资源库中的文件夹顺序并将其应用到文件夹树。</summary>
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
            // 打开过程中资源库已关闭。
        }
        catch (ObjectDisposedException)
        {
            // 打开过程中资源库已关闭。
        }
        catch (Exception exception)
        {
            StatusText = $"读取文件夹顺序失败：{exception.Message}";
        }
    }

    /// <summary>把文件夹排序模式和顶层文件夹的手动顺序写入资源库。</summary>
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
            // 保存过程中资源库已关闭。
        }
        catch (ObjectDisposedException)
        {
            // 保存过程中资源库已关闭。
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

    /// <summary>状态栏中显示的一条进度报告。</summary>
    private readonly record struct StatusProgress(string Text, double Percent, bool IsIndeterminate = false);
}
