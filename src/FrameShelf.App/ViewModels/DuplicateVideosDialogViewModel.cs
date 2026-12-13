using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// State of the "find suspected duplicate videos" window: scans the folder selected in the tree by the
/// durations of its videos, shows the groups with their thumbnails and the preview player of the
/// selected row, and lets the user mark copies for removal.
/// </summary>
/// <remarks>
/// <para>
/// The scan itself runs in <see cref="IDuplicateScanService"/>; this view model only decides the scope
/// (the selected folder, optionally with its subfolders) and the tolerance. Changing the tolerance
/// re-groups the candidates the last scan returned, so the disk is not touched again; changing the
/// scope needs a new scan because other videos may have to be measured.
/// </para>
/// <para>
/// The thumbnails come from the same <see cref="ThumbnailLoader"/> pipeline as the cards of the
/// browser, so a thumbnail that was already shown there is served from the cache and no second,
/// separate thumbnail is generated for the dialog.
/// </para>
/// </remarks>
public sealed partial class DuplicateVideosDialogViewModel : ObservableObject, IDisposable
{
    private readonly Library _library;
    private readonly string _folder;
    private readonly ILibraryStore _store;
    private readonly IDuplicateScanService _scan;
    private readonly CancellationToken _libraryToken;
    private readonly ThumbnailLoader _thumbnailLoader;
    private readonly List<DuplicateCandidate> _candidates = [];

    private CancellationTokenSource? _scanCancellation;
    private Task _scanRun = Task.CompletedTask;
    private int _scanGeneration;
    private DuplicateScanResult? _result;
    private string? _scanError;
    private bool _scanCancelled;
    private bool _disposed;
    private bool _ready;

    /// <summary>Groups the user merged by hand; they override the automatic grouping until dissolved.</summary>
    private readonly List<ManualGroup> _manualGroups = [];

    /// <summary>The row a Shift range starts from, the last one clicked without Ctrl.</summary>
    private DuplicateItemViewModel? _selectionAnchor;

    /// <summary>Creates the dialog state and starts the first scan.</summary>
    /// <param name="library">The open library, used to resolve the paths of the videos.</param>
    /// <param name="folder">Library-relative folder selected in the tree.</param>
    /// <param name="store">Store of the open library.</param>
    /// <param name="scan">The comparison itself.</param>
    /// <param name="thumbnailService">Used by the thumbnails, which share the browser's cache.</param>
    /// <param name="preview">The player panel of the right column; owned by this view model.</param>
    /// <param name="libraryToken">Cancelled when the library is closed.</param>
    public DuplicateVideosDialogViewModel(
        Library library,
        string folder,
        ILibraryStore store,
        IDuplicateScanService scan,
        IThumbnailService thumbnailService,
        PreviewViewModel preview,
        CancellationToken libraryToken)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        _folder = folder ?? throw new ArgumentNullException(nameof(folder));
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _scan = scan ?? throw new ArgumentNullException(nameof(scan));
        _libraryToken = libraryToken;

        ArgumentNullException.ThrowIfNull(thumbnailService);
        ArgumentNullException.ThrowIfNull(preview);

        _thumbnailLoader = new ThumbnailLoader(thumbnailService);
        _selectedTolerance = DuplicateScanRules.DefaultTolerance;

        Preview = preview;

        // The duplicate window compares copies; progress markers would only take room away from the
        // player, so the preview hides that strip and does not read the marker table.
        Preview.MarkerEditingEnabled = false;
        Preview.StatusRequested += OnPreviewStatus;

        _ready = true;
        _scanRun = ScanAsync();
    }

    /// <summary>The player panel bound by the right column of the window.</summary>
    public PreviewViewModel Preview { get; }

    /// <summary>The groups of suspected duplicates, in length order.</summary>
    public ObservableCollection<DuplicateGroupViewModel> Groups { get; } = [];

    public IReadOnlyList<DuplicateToleranceOption> ToleranceOptions => DuplicateScanRules.ToleranceOptions;

    /// <summary>Folder label shown in the header, for example <c>旅行\2024</c>.</summary>
    public string FolderLabel => _folder.Length == 0 ? "资源库根目录" : _folder;

    public string ScopeText => IncludeSubfolders ? $"{FolderLabel}（含子文件夹）" : FolderLabel;

    [ObservableProperty]
    private DuplicateToleranceOption _selectedTolerance;

    [ObservableProperty]
    private bool _includeSubfolders;

    /// <summary>
    /// True when the thumbnails are compared on top of the lengths. Turning it off keeps the scan to
    /// the durations — no thumbnail is generated — and the rows then say "画面未知".
    /// </summary>
    [ObservableProperty]
    private bool _compareThumbnails = true;

    [ObservableProperty]
    private bool _isScanning;

    /// <summary>Percent of the duration measuring that the window shows while it runs.</summary>
    [ObservableProperty]
    private double _scanPercent;

    [ObservableProperty]
    private string _scanText = string.Empty;

    [ObservableProperty]
    private string _summaryText = "正在查找疑似重复的视频…";

    /// <summary>Text shown in the middle of the list while there is nothing to display.</summary>
    [ObservableProperty]
    private string _emptyMessage = string.Empty;

    /// <summary>Second line of the header: what was skipped and why.</summary>
    [ObservableProperty]
    private string _detailText = string.Empty;

    /// <summary>The row the preview shows, or null while there is none.</summary>
    [ObservableProperty]
    private DuplicateItemViewModel? _currentItem;

    /// <summary>Set when the window has to close; the result is in <see cref="Result"/>.</summary>
    public DuplicateDialogResult? Result { get; private set; }

    /// <summary>Raised when the view model wants the window to close.</summary>
    public event Action? CloseRequested;

    public bool HasGroups => Groups.Count > 0;

    public bool HasDetailText => DetailText.Length > 0;

    public bool HasEmptyMessage => EmptyMessage.Length > 0;

    /// <summary>True while the scan can still be stopped, which is only while one runs.</summary>
    public bool CanCancelScan => IsScanning;

    public int SelectedCount => Groups.SelectMany(group => group.Items).Count(item => item.IsChecked);

    public long SelectedSizeBytes =>
        Groups.SelectMany(group => group.Items)
            .Where(item => item.IsChecked)
            .Sum(item => item.Record.SizeBytes);

    public string SelectionText => SelectedCount == 0
        ? "勾选要移出资源库的副本"
        : $"已选 {SelectedCount} 项 · 可释放约 {FormatHelpers.FormatSize(SelectedSizeBytes)}";

    public bool CanRemoveSelection => !IsScanning && SelectedCount > 0;

    public bool CanRevealCurrent => CurrentItem is not null;

    /// <summary>Rows selected with Ctrl / Shift, the candidates of the next manual merge.</summary>
    public int SelectedRowCount => SelectedRows.Count;

    public string MergeHintText => SelectedRowCount == 0
        ? "Ctrl / Shift 点击可多选行，再点「合并所选」；合并后可用「设为保留」指定保留项"
        : $"已选 {SelectedRowCount} 行";

    /// <summary>At least two rows are needed to build a group out of them.</summary>
    public bool CanMergeSelection => !IsScanning && SelectedRowCount >= 2;

    /// <summary>True when at least one selected row belongs to a hand-made group.</summary>
    public bool CanDissolveSelection =>
        !IsScanning && Groups.Any(group => group.IsManual && group.Items.Any(item => item.IsSelected));

    /// <summary>
    /// True when the row shown in the preview can become the kept copy of its hand-made group. Only
    /// hand-made groups allow that: an automatic group keeps the largest file as its suggestion.
    /// </summary>
    public bool CanSetKeepCurrent =>
        !IsScanning
        && CurrentItem is { } item
        && FindManualGroup(item.Id) is { } manual
        && manual.KeepId != item.Id;

    private List<DuplicateItemViewModel> SelectedRows =>
        Groups.SelectMany(group => group.Items).Where(item => item.IsSelected).ToList();

    /// <summary>Waits for the scan that was started when the dialog was created (used by tests).</summary>
    public Task WaitForScanAsync() => _scanRun;

    /// <summary>
    /// Loads the thumbnail of a row through the browser's thumbnail pipeline. Called when the row
    /// becomes visible; a failure leaves the placeholder in place instead of failing the window.
    /// </summary>
    public async Task LoadThumbnailAsync(DuplicateItemViewModel item)
    {
        ArgumentNullException.ThrowIfNull(item);

        if (_disposed || item.ThumbnailRequested)
        {
            return;
        }

        item.ThumbnailRequested = true;

        try
        {
            item.Thumbnail = await _thumbnailLoader.LoadAsync(_library, item.Record, _libraryToken);
        }
        catch (OperationCanceledException)
        {
            // The window or the library was closed while the thumbnail was being produced.
        }
    }

    /// <summary>Makes a row the one the preview shows.</summary>
    public void SelectItem(DuplicateItemViewModel? item)
    {
        foreach (var candidate in Groups.SelectMany(group => group.Items))
        {
            candidate.IsCurrent = ReferenceEquals(candidate, item);
        }

        CurrentItem = item;
        OnPropertyChanged(nameof(CanRevealCurrent));
        UpdateCommandStates();

        if (item is null)
        {
            Preview.Stop();
        }
        else
        {
            Preview.Show(_library, item.Record);
        }
    }

    /// <summary>Moves the preview to the previous or the next row and returns true when it moved.</summary>
    public bool MoveSelection(int delta)
    {
        var items = Groups.SelectMany(group => group.Items).ToList();

        if (items.Count == 0)
        {
            return false;
        }

        var index = CurrentItem is null ? -1 : items.IndexOf(CurrentItem);
        var target = Math.Clamp(index + delta, 0, items.Count - 1);

        if (target == index)
        {
            return false;
        }

        SelectItem(items[target]);
        return true;
    }

    /// <summary>
    /// Handles a click on a row: the preview always follows the clicked row, and Ctrl / Shift build
    /// the multi-selection the manual merge works on, the same way the browser selects cards.
    /// </summary>
    public void HandleRowClick(DuplicateItemViewModel item, bool control, bool shift)
    {
        ArgumentNullException.ThrowIfNull(item);

        var rows = Groups.SelectMany(group => group.Items).ToList();

        if (!rows.Contains(item))
        {
            return;
        }

        if (shift && _selectionAnchor is { } anchor && rows.Contains(anchor))
        {
            if (!control)
            {
                foreach (var row in rows)
                {
                    row.IsSelected = false;
                }
            }

            var start = rows.IndexOf(anchor);
            var end = rows.IndexOf(item);

            if (start > end)
            {
                (start, end) = (end, start);
            }

            for (var index = start; index <= end; index++)
            {
                rows[index].IsSelected = true;
            }
        }
        else if (control)
        {
            item.IsSelected = !item.IsSelected;
            _selectionAnchor = item;
        }
        else
        {
            foreach (var row in rows)
            {
                row.IsSelected = false;
            }

            item.IsSelected = true;
            _selectionAnchor = item;
        }

        SelectItem(item);
        NotifySelectionState();
    }

    /// <summary>Merges the selected rows into one hand-made group, regardless of their durations.</summary>
    [RelayCommand(CanExecute = nameof(CanMergeSelection))]
    private void MergeSelected()
    {
        var selected = SelectedRows;

        if (selected.Count < 2)
        {
            return;
        }

        var ids = selected.Select(item => item.Id).Distinct().ToList();

        // Extending an existing hand-made group keeps the copy the user already chose there.
        var existing = _manualGroups.FirstOrDefault(group => ids.All(group.MediaIds.Contains));
        var previousKeep = existing?.KeepId;

        foreach (var manual in _manualGroups)
        {
            manual.MediaIds.RemoveAll(ids.Contains);
        }

        _manualGroups.RemoveAll(manual => manual.MediaIds.Count < 2);

        var target = existing is not null && _manualGroups.Contains(existing) ? existing : new ManualGroup();

        if (!_manualGroups.Contains(target))
        {
            _manualGroups.Add(target);
        }

        foreach (var id in ids)
        {
            if (!target.MediaIds.Contains(id))
            {
                target.MediaIds.Add(id);
            }
        }

        // 0 means "no choice yet": the rebuild then proposes the largest file of the group.
        target.KeepId = previousKeep is { } keep && ids.Contains(keep) ? keep : 0;

        RebuildGroups();

        var kept = Groups
            .SelectMany(group => group.Items)
            .FirstOrDefault(item => item.Id == target.KeepId);

        SelectItem(kept ?? Groups.FirstOrDefault()?.Items.FirstOrDefault());
        NotifySelectionState();
    }

    /// <summary>Dissolves every hand-made group that contains a selected row.</summary>
    [RelayCommand(CanExecute = nameof(CanDissolveSelection))]
    private void DissolveSelected()
    {
        var ids = SelectedRows.Select(item => item.Id).ToHashSet();

        if (ids.Count == 0 || _manualGroups.RemoveAll(group => group.MediaIds.Any(ids.Contains)) == 0)
        {
            return;
        }

        RebuildGroups();
        NotifySelectionState();
    }

    /// <summary>Makes the row shown in the preview the kept copy of its hand-made group.</summary>
    [RelayCommand(CanExecute = nameof(CanSetKeepCurrent))]
    private void SetKeep()
    {
        if (CurrentItem is not { } item || FindManualGroup(item.Id) is not { } manual)
        {
            return;
        }

        manual.KeepId = item.Id;
        RebuildGroups(selectId: item.Id);
        NotifySelectionState();
    }

    private ManualGroup? FindManualGroup(long mediaId) =>
        _manualGroups.FirstOrDefault(group => group.MediaIds.Contains(mediaId));

    [RelayCommand]
    private void SelectAllButKeep()
    {
        foreach (var item in Groups.SelectMany(group => group.Items))
        {
            // A video without a matching picture has no copy to remove.
            item.IsChecked = !item.IsAlone && !item.IsSuggestedKeep;
        }
    }

    [RelayCommand]
    private void ClearSelection()
    {
        foreach (var item in Groups.SelectMany(group => group.Items))
        {
            item.IsChecked = false;
        }
    }

    [RelayCommand(CanExecute = nameof(CanRemoveSelection))]
    private void RemoveSelected()
    {
        var records = Groups
            .SelectMany(group => group.Items)
            .Where(item => item.IsChecked)
            .Select(item => item.Record)
            .ToList();

        if (records.Count == 0)
        {
            return;
        }

        Result = new DuplicateDialogResult(records, null);
        CloseRequested?.Invoke();
    }

    [RelayCommand(CanExecute = nameof(CanRevealCurrent))]
    private void Reveal()
    {
        if (CurrentItem is not { } item)
        {
            return;
        }

        Result = new DuplicateDialogResult([], item.Record);
        CloseRequested?.Invoke();
    }

    /// <summary>Opens the row the preview shows with the program Windows uses for its file type.</summary>
    [RelayCommand(CanExecute = nameof(CanRevealCurrent))]
    private void OpenExternal()
    {
        if (CurrentItem is not { } item)
        {
            return;
        }

        var path = item.Record.ResolvePath(_library.RootPath);

        try
        {
            Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });
        }
        catch (Exception exception)
        {
            Preview.Message = $"无法打开：{exception.Message}";
        }
    }

    [RelayCommand]
    private void CancelScan() => _scanCancellation?.Cancel();

    [RelayCommand]
    private void Rescan() => _scanRun = ScanAsync();

    [RelayCommand]
    private void Close() => CloseRequested?.Invoke();

    /// <inheritdoc />
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        Preview.StatusRequested -= OnPreviewStatus;

        // Only cancelled here: the scan owns the disposal of its token source, so releasing it from
        // this thread cannot pull the token out from under a pending Task.Delay or metadata read.
        _scanCancellation?.Cancel();
        _scanCancellation = null;

        _thumbnailLoader.Dispose();
        Preview.Stop();
        Preview.Dispose();
    }

    private async Task ScanAsync()
    {
        if (_disposed)
        {
            return;
        }

        var cancellation = new CancellationTokenSource();
        var previous = Interlocked.Exchange(ref _scanCancellation, cancellation);

        // A superseded scan is cancelled, not disposed: it disposes its own token source when it
        // unwinds, which happens after any read it already started has finished.
        previous?.Cancel();

        var generation = ++_scanGeneration;
        _scanCancelled = false;
        _scanError = null;

        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellation.Token, _libraryToken);

        IsScanning = true;
        ScanPercent = 0;
        ScanText = "正在采集视频时长…";
        SummaryText = "正在采集视频时长，采集完成后自动开始比对。";

        // A scan never shows the groups of an older one: the comparison only starts once every
        // duration of the folder has been collected, so results must not stay on screen meanwhile.
        ClearResult();
        UpdateCommandStates();

        try
        {
            var scope = new MediaQuery
            {
                LocationKind = MediaLocationKind.Library,
                Folder = _folder,
                IncludeSubfolders = IncludeSubfolders
            };

            var options = new DuplicateScanOptions
            {
                ToleranceMs = SelectedTolerance.ToleranceMs,
                IncludeSubfolders = IncludeSubfolders,
                CompareThumbnails = CompareThumbnails
            };

            // Progress is raised on the UI thread, but a scan that is already superseded must not
            // paint its numbers over the one that replaced it.
            var progress = new Progress<DuplicateScanProgress>(value =>
            {
                if (generation == _scanGeneration && !_disposed)
                {
                    ShowScanProgress(value);
                }
            });

            var result = await _scan.ScanAsync(_library, _store, scope, options, progress, linked.Token);

            if (generation != _scanGeneration || _disposed)
            {
                return;
            }

            _result = result;
            _candidates.Clear();
            _candidates.AddRange(result.Candidates);

            RebuildGroups();
            UpdateSummary();
        }
        catch (OperationCanceledException) when (generation == _scanGeneration)
        {
            _scanCancelled = true;
            SummaryText = "扫描已取消。";
        }
        catch (Exception exception)
        {
            if (generation == _scanGeneration)
            {
                // Kept for UpdateEmptyState, which runs from the finally block as well; the header
                // line shows it too, so a failed rescan over an older result is not silent.
                _scanError = exception.Message;
                SummaryText = "查重失败。";
                DetailText = $"查重失败：{exception.Message}";
                OnPropertyChanged(nameof(HasDetailText));
            }
        }
        finally
        {
            if (generation == _scanGeneration)
            {
                IsScanning = false;
                ScanText = string.Empty;
                ScanPercent = 0;
                UpdateEmptyState();
                UpdateCommandStates();
            }

            if (ReferenceEquals(_scanCancellation, cancellation))
            {
                _scanCancellation = null;
            }

            cancellation.Dispose();
        }
    }

    private void ShowScanProgress(DuplicateScanProgress progress)
    {
        if (progress.Stage == DuplicateScanStage.MeasuringDurations)
        {
            ScanText = progress.Total > 0
                ? $"正在采集视频时长 {progress.Completed}/{progress.Total}"
                : "正在采集视频时长…";
            ScanPercent = progress.Total > 0
                ? Math.Clamp(progress.Completed * 100.0 / progress.Total, 0, 100)
                : 0;
            return;
        }

        if (progress.Stage == DuplicateScanStage.ComparingThumbnails)
        {
            ScanText = progress.Total > 0
                ? $"正在比对画面 {progress.Completed}/{progress.Total}"
                : "正在比对画面…";
            ScanPercent = progress.Total > 0
                ? Math.Clamp(progress.Completed * 100.0 / progress.Total, 0, 100)
                : 0;
            return;
        }

        // Every duration and every available picture is known at this point; the comparison itself is
        // a pure in-memory step.
        ScanText = "正在比对时长…";
        ScanPercent = 100;
    }

    /// <summary>
    /// Drops the result of a previous scan. The list is only filled after all durations of the folder
    /// have been collected, so a running scan must not leave the groups of an older scan on screen.
    /// </summary>
    private void ClearResult()
    {
        foreach (var item in Groups.SelectMany(group => group.Items))
        {
            item.PropertyChanged -= OnItemPropertyChanged;
        }

        Groups.Clear();
        _result = null;
        _candidates.Clear();
        DetailText = string.Empty;

        OnPropertyChanged(nameof(HasGroups));
        OnPropertyChanged(nameof(HasDetailText));
        _selectionAnchor = null;
        SelectItem(null);
        UpdateSelectionSummary();
        NotifySelectionState();
        UpdateEmptyState();
    }

    /// <summary>
    /// Rebuilds the groups from the candidates of the last scan and the hand-made groups. Called after
    /// a scan finished, whenever the tolerance changes, and after every manual merge; only the last
    /// case needs the disk-free regrouping.
    /// </summary>
    /// <param name="selectId">Row to show in the preview afterwards, or null for the first row.</param>
    private void RebuildGroups(long? selectId = null)
    {
        foreach (var item in Groups.SelectMany(group => group.Items))
        {
            item.PropertyChanged -= OnItemPropertyChanged;
        }

        // When the pictures were compared, the length groups are split by picture: two different
        // clips with the same length become two groups, and a clip that matches nothing is listed
        // alone so it does not disappear from the result. Hand-made groups override all of that.
        var picturesCompared = _result?.ComparedThumbnails ?? CompareThumbnails;
        var automaticGroups = DuplicateScanRules.Group(
            _candidates,
            SelectedTolerance.ToleranceMs,
            picturesCompared);

        var groups = ApplyManualGroups(automaticGroups);

        Groups.Clear();
        _selectionAnchor = null;

        foreach (var group in groups)
        {
            var viewModel = new DuplicateGroupViewModel(
                group,
                SelectedTolerance.ToleranceMs,
                picturesCompared);

            foreach (var item in viewModel.Items)
            {
                item.PropertyChanged += OnItemPropertyChanged;
            }

            Groups.Add(viewModel);
        }

        OnPropertyChanged(nameof(HasGroups));
        UpdateEmptyState();
        UpdateSelectionSummary();
        NotifySelectionState();

        var selected = selectId is { } id
            ? Groups.SelectMany(group => group.Items).FirstOrDefault(item => item.Id == id)
            : null;

        SelectItem(selected ?? Groups.FirstOrDefault()?.Items.FirstOrDefault());
    }

    /// <summary>
    /// Puts the hand-made groups in front of the automatic ones and removes their members from the
    /// automatic groups they came from. Ids that are no longer part of the scan (the folder changed)
    /// are dropped, and a group that falls below two members disappears. The kept copy of a hand-made
    /// group is the one the user chose, or the largest file when nothing was chosen yet.
    /// </summary>
    private List<DuplicateGroup> ApplyManualGroups(IReadOnlyList<DuplicateGroup> automaticGroups)
    {
        if (_manualGroups.Count == 0)
        {
            return [.. automaticGroups];
        }

        var candidatesById = _candidates.ToDictionary(candidate => candidate.Record.Id);

        foreach (var manual in _manualGroups)
        {
            manual.MediaIds.RemoveAll(id => !candidatesById.ContainsKey(id));
        }

        _manualGroups.RemoveAll(manual => manual.MediaIds.Count < 2);

        var claimed = new HashSet<long>();
        var groups = new List<DuplicateGroup>();

        foreach (var manual in _manualGroups)
        {
            var items = manual.MediaIds
                .Distinct()
                .Select(id => candidatesById[id])
                .OrderBy(candidate => candidate.DurationMs)
                .ThenBy(candidate => candidate.Record.FileName, StringComparer.OrdinalIgnoreCase)
                .ToList();

            if (items.Count < 2)
            {
                continue;
            }

            var keep = items.FirstOrDefault(candidate => candidate.Record.Id == manual.KeepId)
                ?? DuplicateScanRules.PickSuggestedKeep(items);

            foreach (var candidate in items)
            {
                candidate.IsSuggestedKeep = ReferenceEquals(candidate, keep);
            }

            manual.KeepId = keep.Record.Id;
            claimed.UnionWith(items.Select(candidate => candidate.Record.Id));

            groups.Add(new DuplicateGroup
            {
                Items = items,
                VisualKind = DuplicateGroupVisualKind.Manual
            });
        }

        foreach (var group in automaticGroups)
        {
            var remaining = group.Items
                .Where(candidate => !claimed.Contains(candidate.Record.Id))
                .ToList();

            if (remaining.Count == 0)
            {
                continue;
            }

            if (remaining.Count == group.Items.Count)
            {
                groups.Add(group);
                continue;
            }

            // The group lost members to a hand-made group: re-pick its kept copy among the rest.
            if (remaining.Count == 1)
            {
                // A single leftover has no copy left in its group, so it is not a "keep" candidate.
                remaining[0].IsSuggestedKeep = false;

                groups.Add(new DuplicateGroup
                {
                    Items = remaining,
                    VisualKind = DuplicateGroupVisualKind.SinglePicture
                });

                continue;
            }

            var keep = remaining.FirstOrDefault(candidate => candidate.IsSuggestedKeep)
                ?? DuplicateScanRules.PickSuggestedKeep(remaining);

            foreach (var candidate in remaining)
            {
                candidate.IsSuggestedKeep = ReferenceEquals(candidate, keep);
            }

            groups.Add(new DuplicateGroup
            {
                Items = remaining,
                VisualKind = group.VisualKind
            });
        }

        return groups;
    }

    private void UpdateSummary()
    {
        if (_result is null)
        {
            return;
        }

        var duplicateGroups = Groups.Where(group => group.Items.Count >= 2).ToList();
        var duplicated = duplicateGroups.Sum(group => group.Items.Count);
        var alone = Groups.Count - duplicateGroups.Count;

        var visual = _result.ComparedThumbnails
            ? _result.FingerprintMissingCount > 0
                ? $" · 画面比对 {_result.FingerprintedCount} 个（{_result.FingerprintMissingCount} 个无缩略图）"
                : $" · 画面比对 {_result.FingerprintedCount} 个"
            : string.Empty;

        var aloneText = alone > 0 ? $" · 画面不同 {alone} 个" : string.Empty;

        SummaryText = _result.VideoCount == 0
            ? "这个文件夹里没有视频。"
            : $"视频 {_result.VideoCount} 个 · 已比对 {_result.ComparedCount} 个 · 疑似重复 {duplicateGroups.Count} 组（{duplicated} 个视频）{aloneText}{visual}";

        var skipped = new List<string>();

        if (_result.UnreadableCount > 0)
        {
            skipped.Add($"{_result.UnreadableCount} 个视频读不出时长");
        }

        if (_result.MissingCount > 0)
        {
            skipped.Add($"{_result.MissingCount} 个视频已丢失");
        }

        var hint = _result.ComparedThumbnails && _result.FingerprintedCount > 0
            ? "已同时比对缩略图画面；结果仍是“疑似”，请人工确认。"
            : "仅按时长判断，请人工确认。";

        DetailText = skipped.Count == 0
            ? hint
            : $"未参与比对：{string.Join("，", skipped)}。{hint}";

        OnPropertyChanged(nameof(HasDetailText));
        UpdateEmptyState();
    }

    private void UpdateEmptyState()
    {
        if (Groups.Count > 0 || IsScanning)
        {
            EmptyMessage = string.Empty;
        }
        else if (_scanError is { } error)
        {
            EmptyMessage = $"查重失败：{error}";
        }
        else if (_scanCancelled)
        {
            EmptyMessage = "扫描已取消。";
        }
        else if (_result is null)
        {
            EmptyMessage = string.Empty;
        }
        else if (_result.VideoCount == 0)
        {
            EmptyMessage = "这个文件夹里没有视频，无法按时长比对。";
        }
        else if (_result.ComparedCount <= 1)
        {
            EmptyMessage = _result.ComparedCount == 0
                ? "没有读到任何视频的时长，无法按时长比对。"
                : "只有 1 个视频有可用时长，没有可比对的对象。";
        }
        else
        {
            EmptyMessage = $"没有发现疑似重复的视频（{_result.ComparedCount} 个视频的时长都相差 {DescribeTolerance()} 以上）。";
        }

        OnPropertyChanged(nameof(HasEmptyMessage));
    }

    private string DescribeTolerance() => SelectedTolerance.ToleranceMs <= 0
        ? "完全相同"
        : string.Create(
            System.Globalization.CultureInfo.InvariantCulture,
            $"不到 {SelectedTolerance.ToleranceMs / 1000.0:0.#} 秒");

    private void UpdateSelectionSummary()
    {
        OnPropertyChanged(nameof(SelectedCount));
        OnPropertyChanged(nameof(SelectedSizeBytes));
        OnPropertyChanged(nameof(SelectionText));
        OnPropertyChanged(nameof(CanRemoveSelection));
        UpdateCommandStates();
    }

    private void UpdateCommandStates()
    {
        RemoveSelectedCommand.NotifyCanExecuteChanged();
        RevealCommand.NotifyCanExecuteChanged();
        OpenExternalCommand.NotifyCanExecuteChanged();
        OnPropertyChanged(nameof(CanCancelScan));
        NotifySelectionState();
    }

    /// <summary>Refreshes the texts and the availability of the manual grouping commands.</summary>
    private void NotifySelectionState()
    {
        OnPropertyChanged(nameof(SelectedRowCount));
        OnPropertyChanged(nameof(MergeHintText));
        OnPropertyChanged(nameof(CanMergeSelection));
        OnPropertyChanged(nameof(CanDissolveSelection));
        OnPropertyChanged(nameof(CanSetKeepCurrent));

        MergeSelectedCommand.NotifyCanExecuteChanged();
        DissolveSelectedCommand.NotifyCanExecuteChanged();
        SetKeepCommand.NotifyCanExecuteChanged();
    }

    private void OnItemPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(DuplicateItemViewModel.IsChecked))
        {
            UpdateSelectionSummary();
        }
    }

    private void OnPreviewStatus(string message)
    {
        // The status bar of the main window is behind the modal dialog and cannot be seen while it is
        // open, so messages of the player (for example a failed seek) are dropped here.
        _ = message;
    }

    partial void OnSelectedToleranceChanged(DuplicateToleranceOption value)
    {
        if (!_ready || _result is null)
        {
            return;
        }

        // The durations are already known: only the grouping changes, so the disk stays idle.
        RebuildGroups();
        UpdateSummary();
    }

    partial void OnIncludeSubfoldersChanged(bool value)
    {
        OnPropertyChanged(nameof(ScopeText));

        if (!_ready)
        {
            return;
        }

        // Another set of videos may take part, including ones whose duration was never read.
        _scanRun = ScanAsync();
    }

    partial void OnCompareThumbnailsChanged(bool value)
    {
        if (!_ready)
        {
            return;
        }

        // The pictures have to be hashed (or not) for every candidate, so the scan runs again. The
        // durations are already stored, which keeps this pass to the thumbnails.
        _scanRun = ScanAsync();
    }

    partial void OnIsScanningChanged(bool value)
    {
        OnPropertyChanged(nameof(CanCancelScan));
        OnPropertyChanged(nameof(CanRemoveSelection));
        UpdateCommandStates();
        UpdateEmptyState();
    }

    /// <summary>A group the user merged by hand, kept by media id so it survives a rescan.</summary>
    private sealed class ManualGroup
    {
        public List<long> MediaIds { get; } = [];

        /// <summary>Id of the copy to keep; 0 means "not chosen yet", the rebuild proposes one.</summary>
        public long KeepId { get; set; }
    }
}
