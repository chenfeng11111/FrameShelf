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
/// 「查找疑似重复视频」窗口的状态：按文件夹树中选中文件夹内视频的时长查重，显示带缩略图的分组以及
/// 选中行的预览播放器，并允许用户勾选要移除的副本。
/// </summary>
/// <remarks>
/// <para>
/// 查重本身由 <see cref="IDuplicateScanService"/> 执行；此视图模型只决定范围（选中的文件夹，可选
/// 是否包含子文件夹）和容差。更改容差会对上次查重返回的候选重新分组，不会再次访问磁盘；更改范围则
/// 需要重新查重，因为可能还有其他视频需要采集时长。
/// </para>
/// <para>
/// 缩略图与浏览区的卡片走同一条 <see cref="ThumbnailLoader"/> 流程，因此已经在浏览区显示过的缩略图
/// 会直接从缓存提供，不会为弹窗另外生成一份缩略图。
/// </para>
/// </remarks>
public sealed partial class DuplicateVideosDialogViewModel : ObservableObject, IDisposable
{
    private readonly Library _library;
    private readonly string _folder;
    private readonly ILibraryStore _store;
    private readonly IDuplicateScanService _scan;
    private readonly CancellationToken _libraryToken;
    private readonly IAppSettingsService? _settings;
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

    /// <summary>用户手动合并的分组；在取消合并之前，它们优先于自动分组。</summary>
    private readonly List<ManualGroup> _manualGroups = [];

    /// <summary>Shift 范围选择的起始行，即最后一次不带 Ctrl 点击的行。</summary>
    private DuplicateItemViewModel? _selectionAnchor;

    /// <summary>创建弹窗状态并开始首次查重。</summary>
    /// <param name="library">已打开的资源库，用于解析视频路径。</param>
    /// <param name="folder">文件夹树中选中的、相对于资源库的文件夹。</param>
    /// <param name="store">已打开资源库的存储。</param>
    /// <param name="scan">执行比对的对象本身。</param>
    /// <param name="thumbnailService">供缩略图使用，与浏览区共用缓存。</param>
    /// <param name="preview">右栏的播放器面板；由此视图模型持有。</param>
    /// <param name="libraryToken">资源库关闭时触发取消。</param>
    /// <param name="settings">应用设置，用于恢复并记住上次选择的容差；为 null 时使用默认容差且不保存。</param>
    public DuplicateVideosDialogViewModel(
        Library library,
        string folder,
        ILibraryStore store,
        IDuplicateScanService scan,
        IThumbnailService thumbnailService,
        PreviewViewModel preview,
        CancellationToken libraryToken,
        IAppSettingsService? settings = null)
    {
        _library = library ?? throw new ArgumentNullException(nameof(library));
        _folder = folder ?? throw new ArgumentNullException(nameof(folder));
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _scan = scan ?? throw new ArgumentNullException(nameof(scan));
        _libraryToken = libraryToken;
        _settings = settings;

        ArgumentNullException.ThrowIfNull(thumbnailService);
        ArgumentNullException.ThrowIfNull(preview);

        _thumbnailLoader = new ThumbnailLoader(thumbnailService);
        _selectedTolerance = settings is null
            ? DuplicateScanRules.DefaultTolerance
            : DuplicateScanRules.ResolveTolerance(settings.Current.DuplicateToleranceMs);

        Preview = preview;

        // 查重窗口用来比较副本；进度标记只会占用播放器的空间，所以预览会隐藏该条带，也不读取标记表。
        Preview.MarkerEditingEnabled = false;
        Preview.StatusRequested += OnPreviewStatus;

        _ready = true;
        _scanRun = ScanAsync();
    }

    /// <summary>窗口右栏绑定的播放器面板。</summary>
    public PreviewViewModel Preview { get; }

    /// <summary>疑似重复的分组，按时长排序。</summary>
    public ObservableCollection<DuplicateGroupViewModel> Groups { get; } = [];

    public IReadOnlyList<DuplicateToleranceOption> ToleranceOptions => DuplicateScanRules.ToleranceOptions;

    /// <summary>头部显示的文件夹标签，例如 <c>旅行\2024</c>。</summary>
    public string FolderLabel => _folder.Length == 0 ? "资源库根目录" : _folder;

    public string ScopeText => IncludeSubfolders ? $"{FolderLabel}（含子文件夹）" : FolderLabel;

    [ObservableProperty]
    private DuplicateToleranceOption _selectedTolerance;

    [ObservableProperty]
    private bool _includeSubfolders;

    /// <summary>
    /// 为 true 表示在时长之外还比对缩略图。关闭后查重只按时长进行，不生成缩略图，各行的画面状态
    /// 显示为「画面未知」。
    /// </summary>
    [ObservableProperty]
    private bool _compareThumbnails = true;

    [ObservableProperty]
    private bool _isScanning;

    /// <summary>运行期间窗口显示的时长采集进度百分比。</summary>
    [ObservableProperty]
    private double _scanPercent;

    [ObservableProperty]
    private string _scanText = string.Empty;

    [ObservableProperty]
    private string _summaryText = "正在查找疑似重复的视频…";

    /// <summary>列表中没有内容可显示时，显示在列表中间的提示文字。</summary>
    [ObservableProperty]
    private string _emptyMessage = string.Empty;

    /// <summary>头部第二行：哪些内容未参与比对及原因。</summary>
    [ObservableProperty]
    private string _detailText = string.Empty;

    /// <summary>预览正在显示的行；没有时为 null。</summary>
    [ObservableProperty]
    private DuplicateItemViewModel? _currentItem;

    /// <summary>窗口需要关闭时设置；结果放在 <see cref="Result"/> 中。</summary>
    public DuplicateDialogResult? Result { get; private set; }

    /// <summary>视图模型请求关闭窗口时触发。</summary>
    public event Action? CloseRequested;

    public bool HasGroups => Groups.Count > 0;

    public bool HasDetailText => DetailText.Length > 0;

    public bool HasEmptyMessage => EmptyMessage.Length > 0;

    /// <summary>为 true 表示查重仍可停止，即只有在查重进行中才为 true。</summary>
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

    /// <summary>用 Ctrl / Shift 选中的行，即下一次手动合并的候选。</summary>
    public int SelectedRowCount => SelectedRows.Count;

    public string MergeHintText => SelectedRowCount == 0
        ? "Ctrl / Shift 点击可多选行，再点「合并所选」；合并后可用「设为保留」指定保留项"
        : $"已选 {SelectedRowCount} 行";

    /// <summary>至少需要两行才能合并成一个分组。</summary>
    public bool CanMergeSelection => !IsScanning && SelectedRowCount >= 2;

    /// <summary>为 true 表示至少有一个选中行属于手动合并的分组。</summary>
    public bool CanDissolveSelection =>
        !IsScanning && Groups.Any(group => group.IsManual && group.Items.Any(item => item.IsSelected));

    /// <summary>
    /// 为 true 表示预览中显示的行可以成为其手动分组的保留项。只有手动合并的分组允许这样做：自动
    /// 分组以文件最大的那个作为建议保留项。
    /// </summary>
    public bool CanSetKeepCurrent =>
        !IsScanning
        && CurrentItem is { } item
        && FindManualGroup(item.Id) is { } manual
        && manual.KeepId != item.Id;

    private List<DuplicateItemViewModel> SelectedRows =>
        Groups.SelectMany(group => group.Items).Where(item => item.IsSelected).ToList();

    /// <summary>等待弹窗创建时启动的那次查重（供测试使用）。</summary>
    public Task WaitForScanAsync() => _scanRun;

    /// <summary>
    /// 通过浏览区的缩略图流程加载某一行的缩略图。在该行可见时调用；失败时保留占位图，而不会让
    /// 窗口出错。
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
            // 缩略图生成期间窗口或资源库被关闭。
        }
    }

    /// <summary>把某一行设为预览显示的行。</summary>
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

    /// <summary>把预览移到上一行或下一行，移动成功时返回 true。</summary>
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
    /// 处理行的点击：预览始终跟随被点击的行；Ctrl / Shift 用于构建手动合并所依据的多选，规则与
    /// 浏览区选中卡片一致。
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

    /// <summary>把选中的行合并成一个手动分组，不考虑它们的时长。</summary>
    [RelayCommand(CanExecute = nameof(CanMergeSelection))]
    private void MergeSelected()
    {
        var selected = SelectedRows;

        if (selected.Count < 2)
        {
            return;
        }

        var ids = selected.Select(item => item.Id).Distinct().ToList();

        // 扩展现有的手动分组时，保留用户此前在该分组中已选定的副本。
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

        // 0 表示「尚未选择」：重建分组时会建议组内文件最大的那个。
        target.KeepId = previousKeep is { } keep && ids.Contains(keep) ? keep : 0;

        RebuildGroups();

        var kept = Groups
            .SelectMany(group => group.Items)
            .FirstOrDefault(item => item.Id == target.KeepId);

        SelectItem(kept ?? Groups.FirstOrDefault()?.Items.FirstOrDefault());
        NotifySelectionState();
    }

    /// <summary>取消合并所有包含选中行的手动分组。</summary>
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

    /// <summary>把预览中显示的行设为它所属手动分组的保留项。</summary>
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
            // 画面与其他视频都匹配不上的视频没有副本需要移除。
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

    /// <summary>用 Windows 中该文件类型的默认程序打开预览中显示的行。</summary>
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

        // 这里只做取消：取消源的释放由查重自己负责，这样在此线程释放它，就不会在 Task.Delay 或
        // 元数据读取挂起期间把令牌抽走。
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

        // 被取代的查重只取消、不释放：它在退出时自行释放自己的取消源，而这一步发生在它已启动的
        // 读取全部结束之后。
        previous?.Cancel();

        var generation = ++_scanGeneration;
        _scanCancelled = false;
        _scanError = null;

        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellation.Token, _libraryToken);

        IsScanning = true;
        ScanPercent = 0;
        ScanText = "正在采集视频时长…";
        SummaryText = "正在采集视频时长，采集完成后自动开始比对。";

        // 一次查重绝不显示上一次查重的分组：比对要等文件夹里所有时长都采集完成后才开始，因此这期间
        // 旧结果不能留在界面上。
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

            // 进度在 UI 线程上触发，但已被取代的查重不能把自己的数字覆盖到取代它的那次查重上。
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
                // 保留给 UpdateEmptyState 使用（它在 finally 块中也会执行）；头部那行也会显示它，
                // 这样在旧结果之上重新查重失败时不会悄无声息。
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

        // 此时所有时长和所有可用画面都已取得；比对本身是纯内存操作。
        ScanText = "正在比对时长…";
        ScanPercent = 100;
    }

    /// <summary>
    /// 丢弃上一次查重的结果。列表要等文件夹里所有时长都采集完成后才会填充，因此正在进行的查重不能
    /// 让上一次查重的分组留在界面上。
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
    /// 根据上次查重的候选和手动分组重建分组。在查重结束后、容差变化时以及每次手动合并后调用；
    /// 只有最后一种情况才需要这种不访问磁盘的重新分组。
    /// </summary>
    /// <param name="selectId">重建后在预览中显示的行；为 null 时显示第一行。</param>
    private void RebuildGroups(long? selectId = null)
    {
        foreach (var item in Groups.SelectMany(group => group.Items))
        {
            item.PropertyChanged -= OnItemPropertyChanged;
        }

        // 比对过画面时，时长分组会按画面拆分：两个时长相同但内容不同的片段会变成两个分组，匹配不上
        // 任何画面的片段会单独列出，以免从结果中消失。手动分组优先于以上所有规则。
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
    /// 把手动分组按“组内最短时长”排进自动分组之间（即所选文件中最上面那一行的位置），并把它们的成员
    /// 从原属的自动分组中移除。已不属于本次查重的 id（文件夹变了）会被丢弃，成员少于两个的分组会消失。
    /// 手动分组的保留项是用户选择的那一个；尚未选择时为文件最大的那个。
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
        var manualGroups = new List<DuplicateGroup>();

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

            manualGroups.Add(new DuplicateGroup
            {
                Items = items,
                VisualKind = DuplicateGroupVisualKind.Manual
            });
        }

        var automaticLeftovers = new List<DuplicateGroup>();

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
                automaticLeftovers.Add(group);
                continue;
            }

            // 该分组有成员被手动分组取走：在剩余成员中重新挑选保留项。
            if (remaining.Count == 1)
            {
                // 只剩一个成员时，组内已没有与它对应的副本，因此它不能作为保留项。
                remaining[0].IsSuggestedKeep = false;

                automaticLeftovers.Add(new DuplicateGroup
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

            automaticLeftovers.Add(new DuplicateGroup
            {
                Items = remaining,
                VisualKind = group.VisualKind
            });
        }

        // 按组内最短时长排序，让手动组落在“所选文件中最上面那一行”的位置（结果列表本身按
        // 时长升序），而不是固定排到最前面。时长相同的组保持原顺序，手动组排在自动组之前。
        return manualGroups
            .Concat(automaticLeftovers)
            .OrderBy(group => group.AnchorMs)
            .ThenBy(group => group.VisualKind == DuplicateGroupVisualKind.Manual ? 0 : 1)
            .ToList();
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

    /// <summary>刷新手动分组相关命令的文字与可用状态。</summary>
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
        // 主窗口的状态栏被模态弹窗挡住，弹窗打开期间看不到，所以播放器的消息（例如跳转失败）在这里
        // 直接丢弃。
        _ = message;
    }

    partial void OnSelectedToleranceChanged(DuplicateToleranceOption value)
    {
        PersistTolerance(value.ToleranceMs);

        if (!_ready || _result is null)
        {
            return;
        }

        // 时长已经采集过了：只有分组需要改变，因此不访问磁盘。
        RebuildGroups();
        UpdateSummary();
    }

    /// <summary>记住本次选择的容差供下次查重使用；配置文件不可写时保留在内存中。</summary>
    private void PersistTolerance(long toleranceMs)
    {
        var settings = _settings;

        if (settings is null || settings.Current.DuplicateToleranceMs == toleranceMs)
        {
            return;
        }

        settings.Current.DuplicateToleranceMs = toleranceMs;

        try
        {
            settings.Save();
        }
        catch (Exception)
        {
            // 设置无法写入时，容差在本次会话内依然生效。
        }
    }

    partial void OnIncludeSubfoldersChanged(bool value)
    {
        OnPropertyChanged(nameof(ScopeText));

        if (!_ready)
        {
            return;
        }

        // 参与的视频集合可能变化，也包括那些从未采集过时长的视频。
        _scanRun = ScanAsync();
    }

    partial void OnCompareThumbnailsChanged(bool value)
    {
        if (!_ready)
        {
            return;
        }

        // 每个候选的画面都需要（或不再需要）计算指纹，因此要重新查重。时长已经存下来了，所以这一遍
        // 只处理缩略图。
        _scanRun = ScanAsync();
    }

    partial void OnIsScanningChanged(bool value)
    {
        OnPropertyChanged(nameof(CanCancelScan));
        OnPropertyChanged(nameof(CanRemoveSelection));
        UpdateCommandStates();
        UpdateEmptyState();
    }

    /// <summary>用户手动合并的分组，按媒体 id 保存，以便在重新查重后仍然存在。</summary>
    private sealed class ManualGroup
    {
        public List<long> MediaIds { get; } = [];

        /// <summary>要保留的副本 id；0 表示「尚未选择」，重建分组时会给出建议。</summary>
        public long KeepId { get; set; }
    }
}
