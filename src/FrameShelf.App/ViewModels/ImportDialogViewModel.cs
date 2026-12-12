using System.Collections.ObjectModel;
using System.Collections.Specialized;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The import dialog: source selection, copy, move or reference mode, target folder, progress and result.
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
    /// The mode of the import that is running or that last ran. Progress and result text describe
    /// that mode rather than the radio buttons, so flipping them while an import runs — or after it
    /// finished — never relabels what actually happened.
    /// </summary>
    private ImportMode? _ranMode;

    /// <summary>
    /// Creates the dialog for the current library. <paramref name="initialSources"/> are added to the
    /// source list before the dialog is shown, which is how a drop onto the browser arrives here;
    /// the import mode is still the user's choice.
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

    /// <summary>Raised when the dialog may close (the close button was pressed).</summary>
    public event Action? CloseRequested;

    /// <summary>Reports import progress so the main window status bar can mirror it.</summary>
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

    /// <summary>True once the user started an import; the main window refreshes afterwards.</summary>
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
    /// The mode the radio buttons describe, which is what the start button would run. The dialog is
    /// the only place the mode is picked, so this mapping is the single definition of it: copy is the
    /// default, a move has to be picked on purpose, and everything else is a reference.
    /// </summary>
    public ImportMode SelectedMode =>
        IsCopyMode ? ImportMode.Copy : IsMoveMode ? ImportMode.Move : ImportMode.Reference;

    /// <summary>False while an import runs, so the mode cannot be changed underneath it.</summary>
    public bool CanChooseMode => !IsRunning;

    /// <summary>
    /// One line that says what the start button is about to do. The radio buttons alone were easy to
    /// overlook, which made an import that ran as a copy look like it had chosen its own mode.
    /// </summary>
    public string ModeBanner => SelectedMode switch
    {
        ImportMode.Move => "本次导入：剪切到资源库，原文件会从原位置移走，无法撤销。",
        ImportMode.Reference => "本次导入：仅登记外部引用，文件保留在原位置。",
        _ => "本次导入：复制到资源库，原文件保留在原位置。"
    };

    /// <summary>Start button text that names the mode instead of the neutral "开始导入".</summary>
    public string StartButtonText => SelectedMode switch
    {
        ImportMode.Move => "开始剪切",
        ImportMode.Reference => "开始登记引用",
        _ => "开始复制"
    };

    /// <summary>The mode the progress and result text describe.</summary>
    private ImportMode TextMode => _ranMode ?? SelectedMode;

    /// <summary>Verb of <see cref="TextMode"/>: "复制", "剪切" or "登记引用".</summary>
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

        // From here on the progress and result text describe this mode, even if the radio buttons
        // change while the import runs or after it finished.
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

    /// <summary>Cancels a running import, used when the window is closed.</summary>
    public void CancelIfRunning()
    {
        if (IsRunning)
        {
            _importCancellation?.Cancel();
        }
    }

    /// <summary>Stops candidate enumeration when the dialog closes.</summary>
    public void Dispose()
    {
        _candidateCancellation?.Cancel();
        _candidateCancellation?.Dispose();
        _candidateCancellation = null;
        _importCancellation?.Dispose();
        _importCancellation = null;
    }

    /// <summary>
    /// Adds sources chosen with "添加文件…" / "添加文件夹…" or dropped onto the browser. Nothing is
    /// distinguished here: a source keeps whatever it is, and the import service treats a file as a
    /// single file — copied into the target folder as it is — and a folder as a folder — scanned
    /// recursively, and rebuilt below the target folder. Using one list is what makes a drop
    /// identical to picking the same paths.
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

            // The byte total is what tells a copy apart from a move before starting: on a mechanical
            // disk a large copy is minutes of reading, while the same files can be moved in place.
            CandidateText = candidates.Count == 0
                ? "没有找到可导入的媒体文件。"
                : $"找到 {candidates.Count} 个候选媒体文件（共 {FormatBytes(candidates.Sum(item => item.SizeBytes))}）。";
        }
        catch (OperationCanceledException)
        {
            // Another source change or the dialog closed.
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
            // A move is the only mode whose result a user may want to check afterwards: the files are
            // no longer where they came from. Say so, and only when every file really left its place.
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

    /// <summary>"复制" / "剪切" / "登记引用", the verb the dialog uses for the mode it describes.</summary>
    private static string VerbOf(ImportMode mode) => mode switch
    {
        ImportMode.Move => "剪切",
        ImportMode.Reference => "登记引用",
        _ => "复制"
    };

    /// <summary>Formats a byte count for the candidate line, e.g. "12.3 GB".</summary>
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
        // The three radio buttons are backed by three flags, and the mode is resolved from them. Keep
        // exactly one of them set, so two flags can never disagree — a copy flag left standing next
        // to a move flag used to resolve to a copy, which is the one mix-up that must never happen.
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

    /// <summary>Refreshes every property whose text names the mode the dialog would run.</summary>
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
        // The error list visibility is bound to HasErrors.
    }
}
