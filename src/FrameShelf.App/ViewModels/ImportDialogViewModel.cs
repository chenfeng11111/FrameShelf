using System.Collections.ObjectModel;
using System.Collections.Specialized;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The import dialog: source selection, copy-or-reference mode, target folder, progress and result.
/// </summary>
public partial class ImportDialogViewModel : ObservableObject
{
    private readonly Library _library;
    private readonly ILibraryStore _store;
    private readonly IImportService _importService;
    private readonly IDialogService _dialogs;
    private readonly string? _targetFolder;
    private CancellationTokenSource? _candidateCancellation;
    private CancellationTokenSource? _importCancellation;

    /// <summary>Creates the dialog for the current library.</summary>
    public ImportDialogViewModel(
        Library library,
        ILibraryStore store,
        IImportService importService,
        IDialogService dialogs,
        string? targetFolder)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _importService = importService ?? throw new ArgumentNullException(nameof(importService));
        _dialogs = dialogs ?? throw new ArgumentNullException(nameof(dialogs));
        _targetFolder = string.IsNullOrWhiteSpace(targetFolder) ? null : targetFolder;

        Sources.CollectionChanged += OnSourcesChanged;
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
        get => !IsCopyMode;
        set
        {
            if (value)
            {
                IsCopyMode = false;
            }
        }
    }

    public string TargetSummary => IsCopyMode
        ? $"目标文件夹：{(_targetFolder is null ? "资源库根目录" : $"资源库根目录\\{_targetFolder}")}"
        : "文件保留在原位置，仅登记引用。";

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

        WasStarted = true;
        IsRunning = true;
        ProgressValue = 0;
        ProgressText = "准备导入…";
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
            Mode = IsCopyMode ? ImportMode.Copy : ImportMode.Reference,
            TargetFolder = IsCopyMode ? _targetFolder : null,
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
            SummaryText = "导入已取消，已经导入的媒体会保留在资源库中。";
            ProgressText = "已取消";
        }
        catch (Exception exception)
        {
            SummaryText = $"导入失败：{exception.Message}";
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
            CandidateText = $"找到 {candidates.Count} 个候选媒体文件。";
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
        ProgressText = $"已处理 {progress.ProcessedFiles}/{progress.TotalFiles}";
        CurrentFileText = progress.CurrentFile ?? string.Empty;
        ProgressReported?.Invoke(progress);
    }

    private void ApplyResult(ImportResult result)
    {
        SummaryText =
            $"导入 {result.ImportedCount} 项，跳过 {result.SkippedCount} 项，失败 {result.FailedCount} 项。";

        Errors.Clear();

        foreach (var error in result.Errors)
        {
            Errors.Add(error);
        }

        HasErrors = Errors.Count > 0;
        ProgressText = "完成";
        ProgressValue = 100;
    }

    private void NotifyCommands()
    {
        OnPropertyChanged(nameof(CanStart));
        OnPropertyChanged(nameof(CanClose));
    }

    partial void OnCandidateCountChanged(int value) => NotifyCommands();

    partial void OnIsRunningChanged(bool value) => NotifyCommands();

    partial void OnIsCopyModeChanged(bool value)
    {
        OnPropertyChanged(nameof(IsReferenceMode));
        OnPropertyChanged(nameof(TargetSummary));
    }

    partial void OnHasErrorsChanged(bool value)
    {
        // The error list visibility is bound to HasErrors.
    }
}
