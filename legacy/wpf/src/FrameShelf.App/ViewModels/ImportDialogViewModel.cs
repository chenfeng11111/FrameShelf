using System.Collections.ObjectModel;
using System.Collections.Specialized;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 导入弹窗：来源选择、复制/剪切/引用模式、目标文件夹、进度与结果。
/// </summary>
public partial class ImportDialogViewModel : ObservableObject, IDisposable
{
    private readonly Library _library;
    private readonly ILibraryStore _store;
    private readonly IImportService _importService;
    private readonly IDialogService _dialogs;
    private readonly string? _targetFolder;
    private CancellationTokenSource? _candidateCancellation;
    private CancellationTokenSource? _importCancellation;

    /// <summary>
    /// 正在进行或最近一次进行的导入所使用的模式。进度和结果文案描述的是该模式，而非单选按钮，
    /// 因此无论在导入进行中还是结束后切换单选按钮，都不会改变对实际发生情况的描述。
    /// </summary>
    private ImportMode? _ranMode;

    /// <summary>
    /// 为当前资源库创建该弹窗。<paramref name="initialSources"/> 会在弹窗显示前加入来源列表，
    /// 浏览区上的拖放正是以此方式进入这里的；导入模式仍由用户选择。
    /// </summary>
    public ImportDialogViewModel(
        Library library,
        ILibraryStore store,
        IImportService importService,
        IDialogService dialogs,
        string? targetFolder,
        IReadOnlyList<string>? initialSources = null)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _importService = importService ?? throw new ArgumentNullException(nameof(importService));
        _dialogs = dialogs ?? throw new ArgumentNullException(nameof(dialogs));
        _targetFolder = string.IsNullOrWhiteSpace(targetFolder) ? null : targetFolder;

        Sources.CollectionChanged += OnSourcesChanged;

        if (initialSources is not null)
        {
            AddSources(initialSources);
        }
    }

    /// <summary>弹窗可以关闭时（已按下关闭按钮）触发。</summary>
    public event Action? CloseRequested;

    /// <summary>报告导入进度，以便主窗口状态栏同步显示。</summary>
    public event Action<ImportProgress>? ProgressReported;

    public ObservableCollection<string> Sources { get; } = [];

    public ObservableCollection<string> Errors { get; } = [];

    [ObservableProperty]
    private string? _selectedSource;

    [ObservableProperty]
    private string _candidateText = "尚未选择来源。";

    [ObservableProperty]
    private int _candidateCount;

    [ObservableProperty]
    private bool _isEnumerating;

    [ObservableProperty]
    private bool _isCopyMode = true;

    [ObservableProperty]
    private bool _isMoveMode;

    [ObservableProperty]
    private bool _isRunning;

    [ObservableProperty]
    private string _summaryText = string.Empty;

    [ObservableProperty]
    private string _progressText = string.Empty;

    [ObservableProperty]
    private string _currentFileText = string.Empty;

    [ObservableProperty]
    private double _progressValue;

    [ObservableProperty]
    private bool _hasErrors;

    /// <summary>用户开始导入后为 true；主窗口随后会刷新。</summary>
    public bool WasStarted { get; private set; }

    public bool IsReferenceMode
    {
        get => !IsCopyMode && !IsMoveMode;
        set
        {
            if (value)
            {
                IsCopyMode = false;
                IsMoveMode = false;
            }
        }
    }

    /// <summary>
    /// 单选按钮所描述的模式，也就是开始按钮将要执行的模式。弹窗是选择该模式的唯一入口，因此该
    /// 映射就是模式的唯一定义：默认为复制，剪切必须由用户主动选择，其余情况都是引用。
    /// </summary>
    public ImportMode SelectedMode =>
        IsCopyMode ? ImportMode.Copy : IsMoveMode ? ImportMode.Move : ImportMode.Reference;

    /// <summary>导入进行中为 false，因此在导入过程中无法改动模式。</summary>
    public bool CanChooseMode => !IsRunning;

    /// <summary>
    /// 用一行文字说明开始按钮即将执行的操作。只靠单选按钮容易被忽略，致使以复制方式执行的导入
    /// 看起来像是自己选了模式。
    /// </summary>
    public string ModeBanner => SelectedMode switch
    {
        ImportMode.Move => "本次导入：剪切到资源库，原文件会从原位置移走，无法撤销。",
        ImportMode.Reference => "本次导入：仅登记外部引用，文件保留在原位置。",
        _ => "本次导入：复制到资源库，原文件保留在原位置。"
    };

    /// <summary>开始按钮的文案，直接点明模式，而不用中性的「开始导入」。</summary>
    public string StartButtonText => SelectedMode switch
    {
        ImportMode.Move => "开始剪切",
        ImportMode.Reference => "开始登记引用",
        _ => "开始复制"
    };

    /// <summary>进度和结果文案所描述的模式。</summary>
    private ImportMode TextMode => _ranMode ?? SelectedMode;

    /// <summary><see cref="TextMode"/> 的动词：「复制」「剪切」或「登记引用」。</summary>
    private string ModeVerb => VerbOf(TextMode);

    public string TargetSummary
    {
        get
        {
            if (IsReferenceMode)
            {
                return "文件保留在原位置，仅登记引用。";
            }

            var target = _targetFolder is null ? "资源库根目录" : $"资源库根目录\\{_targetFolder}";

            return IsMoveMode
                ? $"目标文件夹：{target}。原文件会从原位置移走。"
                : $"目标文件夹：{target}";
        }
    }

    public bool CanStart => CandidateCount > 0 && !IsRunning;

    public bool CanClose => !IsRunning;

    [RelayCommand]
    private void AddFiles()
    {
        var files = _dialogs.PickMediaFiles();

        if (files is null)
        {
            return;
        }

        AddSources(files);
    }

    [RelayCommand]
    private void AddFolders()
    {
        var folders = _dialogs.PickFolders("选择要导入的文件夹");

        if (folders is null)
        {
            return;
        }

        AddSources(folders);
    }

    [RelayCommand]
    private void RemoveSource()
    {
        if (SelectedSource is null)
        {
            return;
        }

        Sources.Remove(SelectedSource);
        SelectedSource = null;
    }

    [RelayCommand]
    private void ClearSources()
    {
        Sources.Clear();
        SelectedSource = null;
    }

    [RelayCommand]
    private async Task StartImportAsync()
    {
        if (IsRunning || CandidateCount == 0)
        {
            return;
        }

        var mode = SelectedMode;

        if (mode == ImportMode.Move
            && !_dialogs.Confirm(
                $"剪切导入会把 {CandidateCount} 个文件从原位置移走，原位置的文件将被删除且无法恢复。\n确定继续吗？",
                "剪切导入"))
        {
            return;
        }

        // 从此处开始，进度和结果文案描述的就是该模式，即使导入进行中或结束后单选按钮发生
        // 变化也不受影响。
        _ranMode = mode;
        WasStarted = true;
        IsRunning = true;
        ProgressValue = 0;
        ProgressText = $"准备{ModeVerb}…";
        CurrentFileText = string.Empty;
        SummaryText = string.Empty;
        Errors.Clear();
        HasErrors = false;

        _importCancellation?.Dispose();
        _importCancellation = new CancellationTokenSource();
        var cancellation = _importCancellation;

        var request = new ImportRequest
        {
            SourcePaths = Sources.ToList(),
            Mode = mode,
            TargetFolder = mode == ImportMode.Reference ? null : _targetFolder,
            Recursive = true
        };

        var progress = new Progress<ImportProgress>(OnProgress);

        try
        {
            var result = await _importService.ImportAsync(
                _library,
                _store,
                request,
                progress,
                cancellation.Token);

            ApplyResult(result);
        }
        catch (OperationCanceledException)
        {
            SummaryText = $"{ModeVerb}已取消，已经导入的媒体会保留在资源库中。";
            ProgressText = "已取消";
        }
        catch (Exception exception)
        {
            SummaryText = $"{ModeVerb}失败：{exception.Message}";
        }
        finally
        {
            IsRunning = false;
            NotifyCommands();
        }
    }

    [RelayCommand]
    private void CancelImport()
    {
        if (!IsRunning || _importCancellation is null)
        {
            return;
        }

        ProgressText = "正在取消…";
        _importCancellation.Cancel();
    }

    [RelayCommand]
    private void Close()
    {
        if (IsRunning)
        {
            return;
        }

        CloseRequested?.Invoke();
    }

    /// <summary>取消正在进行的导入，用于窗口关闭时。</summary>
    public void CancelIfRunning()
    {
        if (IsRunning)
        {
            _importCancellation?.Cancel();
        }
    }

    /// <summary>在弹窗关闭时停止候选枚举。</summary>
    public void Dispose()
    {
        _candidateCancellation?.Cancel();
        _candidateCancellation?.Dispose();
        _candidateCancellation = null;
        _importCancellation?.Dispose();
        _importCancellation = null;
    }

    /// <summary>
    /// 添加通过「添加文件…」/「添加文件夹…」选择或拖放到浏览区的来源。此处不区分类型：来源保持
    /// 原样，导入服务把文件当作单个文件处理（按原样复制到目标文件夹），把文件夹当作文件夹处理
    /// （递归扫描，并在目标文件夹下重建结构）。共用同一个列表，才使得拖放与选择相同路径完全等价。
    /// </summary>
    private void AddSources(IEnumerable<string> paths)
    {
        foreach (var path in paths)
        {
            if (!string.IsNullOrWhiteSpace(path)
                && !Sources.Contains(path, StringComparer.OrdinalIgnoreCase))
            {
                Sources.Add(path);
            }
        }
    }

    private void OnSourcesChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        ScheduleCandidateRefresh();
    }

    private void ScheduleCandidateRefresh()
    {
        _candidateCancellation?.Cancel();
        _candidateCancellation?.Dispose();
        _candidateCancellation = null;

        if (Sources.Count == 0)
        {
            CandidateCount = 0;
            CandidateText = "尚未选择来源。";
            IsEnumerating = false;
            NotifyCommands();
            return;
        }

        var cancellation = new CancellationTokenSource();
        _candidateCancellation = cancellation;
        IsEnumerating = true;
        CandidateText = "正在扫描来源…";
        CandidateCount = 0;
        NotifyCommands();
        _ = RefreshCandidatesAsync(cancellation);
    }

    private async Task RefreshCandidatesAsync(CancellationTokenSource cancellation)
    {
        try
        {
            var candidates = await _importService.EnumerateCandidatesAsync(
                Sources.ToList(),
                recursive: true,
                cancellation.Token);

            if (cancellation.IsCancellationRequested)
            {
                return;
            }

            CandidateCount = candidates.Count;

            // 字节总数能在开始前区分复制与剪切：在机械硬盘上，复制大文件需要读取数分钟，而同样的
            // 文件可以就地剪切完成。
            CandidateText = candidates.Count == 0
                ? "没有找到可导入的媒体文件。"
                : $"找到 {candidates.Count} 个候选媒体文件（共 {FormatBytes(candidates.Sum(item => item.SizeBytes))}）。";
        }
        catch (OperationCanceledException)
        {
            // 来源再次变化，或弹窗已关闭。
        }
        catch (Exception exception)
        {
            CandidateCount = 0;
            CandidateText = $"扫描来源失败：{exception.Message}";
        }
        finally
        {
            if (ReferenceEquals(_candidateCancellation, cancellation))
            {
                _candidateCancellation = null;
                IsEnumerating = false;
                NotifyCommands();
            }

            cancellation.Dispose();
        }
    }

    private void OnProgress(ImportProgress progress)
    {
        ProgressValue = progress.TotalFiles > 0
            ? progress.ProcessedFiles * 100.0 / progress.TotalFiles
            : 0;
        ProgressText = progress.TotalFiles > 0
            ? $"{ModeVerb}中 {progress.ProcessedFiles}/{progress.TotalFiles}"
            : $"{ModeVerb}中…";
        CurrentFileText = progress.CurrentFile ?? string.Empty;
        ProgressReported?.Invoke(progress);
    }

    private void ApplyResult(ImportResult result)
    {
        SummaryText =
            $"已{ModeVerb} {result.ImportedCount} 项，跳过 {result.SkippedCount} 项，失败 {result.FailedCount} 项。";

        if (result.ImportedCount > 0
            && result.FailedCount == 0
            && result.SkippedCount == 0
            && result.Errors.Count == 0
            && TextMode == ImportMode.Move)
        {
            // 剪切是唯一一种用户事后可能想去核对结果的模式：文件已不在原来的位置。此处给出提示，
            // 且仅在所有文件确实都已离开原位置时才提示。
            SummaryText += "原文件已从原位置移走。";
        }

        Errors.Clear();

        foreach (var error in result.Errors)
        {
            Errors.Add(error);
        }

        HasErrors = Errors.Count > 0;
        ProgressText = $"{ModeVerb}完成";
        ProgressValue = 100;
    }

    private void NotifyCommands()
    {
        OnPropertyChanged(nameof(CanStart));
        OnPropertyChanged(nameof(CanClose));
        OnPropertyChanged(nameof(CanChooseMode));
    }

    /// <summary>「复制」/「剪切」/「登记引用」，即弹窗用来描述其模式的动词。</summary>
    private static string VerbOf(ImportMode mode) => mode switch
    {
        ImportMode.Move => "剪切",
        ImportMode.Reference => "登记引用",
        _ => "复制"
    };

    /// <summary>为候选行格式化字节数，例如「12.3 GB」。</summary>
    private static string FormatBytes(long bytes)
    {
        string[] units = ["B", "KB", "MB", "GB", "TB"];

        double size = bytes;
        var unit = 0;

        while (size >= 1024 && unit < units.Length - 1)
        {
            size /= 1024;
            unit++;
        }

        return unit == 0
            ? $"{bytes} {units[unit]}"
            : $"{size:0.#} {units[unit]}";
    }

    partial void OnCandidateCountChanged(int value) => NotifyCommands();

    partial void OnIsRunningChanged(bool value) => NotifyCommands();

    partial void OnIsCopyModeChanged(bool value)
    {
        // 三个单选按钮由三个标志支撑，模式由它们推导出来。始终只保留其中一个处于设置状态，这样
        // 两个标志永远不会互相矛盾——曾经出现过复制标志与剪切标志同时存在、最终解析为复制的情况，
        // 这是绝不能发生的混淆。
        if (value && IsMoveMode)
        {
            IsMoveMode = false;
        }

        NotifyModeDependentText();
    }

    partial void OnIsMoveModeChanged(bool value)
    {
        if (value && IsCopyMode)
        {
            IsCopyMode = false;
        }

        NotifyModeDependentText();
    }

    /// <summary>刷新所有文案中点明弹窗将执行模式的属性。</summary>
    private void NotifyModeDependentText()
    {
        OnPropertyChanged(nameof(IsReferenceMode));
        OnPropertyChanged(nameof(TargetSummary));
        OnPropertyChanged(nameof(SelectedMode));
        OnPropertyChanged(nameof(ModeBanner));
        OnPropertyChanged(nameof(StartButtonText));
    }

    partial void OnHasErrorsChanged(bool value)
    {
        // 错误列表的可见性绑定到 HasErrors。
    }
}
