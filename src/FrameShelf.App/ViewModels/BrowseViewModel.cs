using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Windows.Input;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 媒体浏览区：查询筛选条件、虚拟化行列表、选中、缩放和缩略图。视图把用户操作转发到这里，
/// 并且只渲染本类公开的集合。
/// </summary>
public partial class BrowseViewModel : ObservableObject
{
    private const double CardGap = 12;
    private const double TextAreaHeight = 52;
    private const double MinCardWidth = 72;
    private const int SearchDebounceMilliseconds = 300;
    private const int MissingCheckChunkSize = 48;

    private readonly ThumbnailLoader _thumbnailLoader;
    private readonly IAppSettingsService _settings;
    private readonly Dictionary<MediaItemViewModel, CancellationTokenSource> _thumbnailRequests = [];
    private readonly HashSet<string> _verifiedPaths = new(StringComparer.OrdinalIgnoreCase);

    private ILibraryStore? _store;
    private CancellationToken _libraryToken;
    private CancellationTokenSource? _reloadCancellation;
    private CancellationTokenSource? _debounceCancellation;
    private MediaItemViewModel? _selectionAnchor;
    private MediaLocationKind? _folderKind;
    private string? _folder;
    private int _generation;
    private int _itemsPerRow;

    /// <summary>选中 <see cref="MediaSortField.Random"/> 时，随机排列所用的种子。</summary>
    private int _randomSeed = Random.Shared.Next();

    /// <summary>视图上报的视口首行；每次重建都以此为锚点。</summary>
    private int _topRow;
    private double _viewportWidth;
    private bool _suppressFilterEvents;
    private bool _suppressSelectionEvents;

    /// <summary>使用给定的缩略图加载器和已保存的缩放级别创建浏览区。</summary>
    public BrowseViewModel(ThumbnailLoader thumbnailLoader, IAppSettingsService settings)
    {
        _thumbnailLoader = thumbnailLoader ?? throw new ArgumentNullException(nameof(thumbnailLoader));
        _settings = settings ?? throw new ArgumentNullException(nameof(settings));
        _itemsPerRow = BrowseZoom.Clamp(settings.Current.ItemsPerRow);

        SortOptions =
        [
            new SortOption(MediaSortField.FileName, "文件名"),
            new SortOption(MediaSortField.Size, "大小"),
            new SortOption(MediaSortField.Duration, "时长"),
            new SortOption(MediaSortField.LastWriteTime, "修改时间"),
            new SortOption(MediaSortField.Rating, "评分"),
            new SortOption(MediaSortField.ImportedAt, "导入时间"),
            new SortOption(MediaSortField.Random, "随机")
        ];

        RatingOptions =
        [
            new RatingFilterOption(0, "不限"),
            new RatingFilterOption(-1, "未评分"),
            new RatingFilterOption(1, "1 星及以上"),
            new RatingFilterOption(2, "2 星及以上"),
            new RatingFilterOption(3, "3 星及以上"),
            new RatingFilterOption(4, "4 星及以上"),
            new RatingFilterOption(5, "5 星及以上")
        ];

        TagMatchOptions =
        [
            new TagMatchOption(TagMatchMode.All, "同时满足"),
            new TagMatchOption(TagMatchMode.Any, "满足任一")
        ];

        _selectedSort = SortOptions[0];
        _selectedRating = RatingOptions[0];
        _selectedTagMatch = TagMatchOptions[0];

        UpdateCardMetrics();
    }

    /// <summary>只要选中项集合或主选中项发生变化就会触发。</summary>
    public event EventHandler? SelectionChanged;

    /// <summary>当按 Enter 或双击要求打开某个媒体文件时触发。</summary>
    public event EventHandler<MediaItemViewModel>? OpenRequested;

    /// <summary>当按 Delete 要求把选中项从资源库中移除时触发。</summary>
    public event EventHandler? RemoveRequested;

    /// <summary>当按 Ctrl+M 要求把选中项移动到另一个文件夹时触发。</summary>
    public event EventHandler? MoveRequested;

    /// <summary>当按 F2 要求重命名所选媒体时触发。</summary>
    public event EventHandler? RenameRequested;

    /// <summary>当文件或文件夹被拖放到浏览区、需要导入时触发。</summary>
    public event EventHandler<IReadOnlyList<string>>? ImportRequested;

    /// <summary>
    /// 行列表重建后触发，并附带需要置于视口顶部的行。重建会丢弃所有容器，而在测量新行时
    /// WPF 会短暂算出更高的视口，从而把偏移量限制到更小的最大值；因此之后必须再次应用滚动
    /// 位置，否则滚动到接近末尾的列表会向前跳一两行。
    /// </summary>
    public event Action<int>? ScrollToRowRequested;

    /// <summary>当“清除筛选”还需要文件夹树回到根目录时触发。</summary>
    public event Action? FolderResetRequested;

    /// <summary>上报一次可恢复的加载错误，便于主视图模型把它显示在状态栏中。</summary>
    public event Action<string>? ErrorOccurred;

    /// <summary>媒体卡片的扁平列表。</summary>
    public ObservableCollection<MediaItemViewModel> Items { get; } = [];

    /// <summary>每行最多 <see cref="ItemsPerRow"/> 张卡片，绑定到虚拟化的外层列表。</summary>
    public ObservableCollection<MediaRowViewModel> Rows { get; private set; } = [];

    /// <summary>标签筛选弹窗中的复选框。</summary>
    public ObservableCollection<TagFilterItemViewModel> FilterTags { get; } = [];

    public IReadOnlyList<SortOption> SortOptions { get; }

    public IReadOnlyList<RatingFilterOption> RatingOptions { get; }

    public IReadOnlyList<TagMatchOption> TagMatchOptions { get; }

    /// <summary>卡片处于随机排列状态时为 true；此时升序/降序选项不适用。</summary>
    public bool IsRandomSort => SelectedSort.Field == MediaSortField.Random;

    [ObservableProperty]
    private SortOption _selectedSort;

    [ObservableProperty]
    private RatingFilterOption _selectedRating;

    [ObservableProperty]
    private TagMatchOption _selectedTagMatch;

    [ObservableProperty]
    private bool _isDescending;

    [ObservableProperty]
    private string? _searchText;

    [ObservableProperty]
    private bool _isLoading;

    [ObservableProperty]
    private int _resultCount;

    [ObservableProperty]
    private MediaItemViewModel? _primarySelected;

    [ObservableProperty]
    private double _cardWidth;

    [ObservableProperty]
    private double _thumbnailHeight;

    [ObservableProperty]
    private double _cardHeight;

    [ObservableProperty]
    private double _rowHeight;

    private bool _hasLibrary;

    /// <summary>资源库已打开且浏览区正在显示其媒体时为 true。</summary>
    public bool HasLibrary
    {
        get => _hasLibrary;
        private set
        {
            if (_hasLibrary == value)
            {
                return;
            }

            _hasLibrary = value;
            OnPropertyChanged();
            OnPropertyChanged(nameof(IsEmptyLibrary));
        }
    }

    /// <summary>每行卡片数，从 2（最大卡片）到 10（最小卡片）。</summary>
    public int ItemsPerRow => _itemsPerRow;

    public string ZoomLabel => $"每行 {ItemsPerRow} 个";

    public string ResultCountText => $"显示 {ResultCount} 项";

    public string TagFilterSummary => CheckedTagIds.Count == 0
        ? "标签筛选"
        : $"标签筛选（{CheckedTagIds.Count}）";

    private bool HasQueryFilters =>
        !string.IsNullOrWhiteSpace(SearchText)
        || SelectedRating.Value != 0
        || CheckedTagIds.Count > 0;

    public bool HasFilters => HasQueryFilters || _folderKind is not null;

    public bool IsEmptyResult => !IsLoading && ResultCount == 0;

    /// <summary>资源库已打开、但当前查询没有任何匹配时为 true。</summary>
    public bool IsEmptyLibrary => HasLibrary && IsEmptyResult;

    public string EmptyMessage => HasQueryFilters
        ? "没有符合筛选条件的媒体"
        : _folderKind switch
        {
            MediaLocationKind.Library => "这个文件夹还没有媒体，可以把文件拖到这里，或点击“导入…”。",
            MediaLocationKind.Referenced => "这个文件夹还没有媒体。",
            _ => "资源库中还没有媒体，把文件拖到这里，或点击“导入…”添加。"
        };

    /// <summary>
    /// 外部文件拖放进来时，导入弹窗将提供的默认目标文件夹：与导入按钮一样，取文件夹树中选中
    /// 的那个文件夹。外部引用文件夹不是导入目标，因此兜底到资源库根目录。用户仍需在弹窗中
    /// 选择复制、移动还是引用。
    /// </summary>
    public string DropTargetLabel =>
        _folderKind is MediaLocationKind.Library && !string.IsNullOrEmpty(_folder)
            ? $"默认目标文件夹：{_folder}"
            : "默认目标文件夹：资源库根目录";

    /// <summary>缩放滑块的最大值，对应最小的卡片。</summary>
    public double ZoomSliderMaximum => BrowseZoom.MaxItemsPerRow - BrowseZoom.MinItemsPerRow;

    /// <summary>缩放滑块的值：0 表示每行十个，8 表示每行两个。</summary>
    public double ZoomSliderValue
    {
        get => BrowseZoom.MaxItemsPerRow - _itemsPerRow;
        set
        {
            if (!double.IsFinite(value))
            {
                return;
            }

            SetItemsPerRow(BrowseZoom.Clamp(BrowseZoom.MaxItemsPerRow - (int)Math.Round(value)), persist: true);
        }
    }

    /// <summary>按显示顺序排列的选中项。</summary>
    public IReadOnlyList<MediaItemViewModel> SelectedItems =>
        Items.Where(item => item.IsSelected).ToList();

    /// <summary>
    /// 当前用于筛选和排序的查询条件。后台工作用它先处理屏幕上的媒体，再处理资源库中的
    /// 其余部分。
    /// </summary>
    public MediaQuery CurrentQuery => BuildQuery();

    private IReadOnlyList<long> CheckedTagIds =>
        FilterTags.Where(tag => tag.IsChecked).Select(tag => tag.Id).ToList();

    /// <summary>把浏览区绑定到资源库存储，并重置所有筛选条件。</summary>
    public void Attach(ILibraryStore store, CancellationToken libraryToken)
    {
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _libraryToken = libraryToken;
        _verifiedPaths.Clear();
        HasLibrary = true;
        ResetForLibrary();
    }

    /// <summary>忘记哪些文件已经检查过，使下一次重新加载时再次查看磁盘。</summary>
    public void ClearFileVerification() => _verifiedPaths.Clear();

    /// <summary>取消挂起的工作，并在资源库关闭时清空浏览区。</summary>
    public void Detach()
    {
        _store = null;
        _generation++;
        CancelReloads();
        CancelThumbnailRequests();
        ClearItems();
        _verifiedPaths.Clear();
        FilterTags.Clear();
        _folderKind = null;
        _folder = null;
        _selectionAnchor = null;
        PrimarySelected = null;
        ResultCount = 0;
        IsLoading = false;
        HasLibrary = false;
        NotifyFilterState();
    }

    /// <summary>替换标签筛选列表，并保留仍然存在的已勾选标签。</summary>
    public void SetFilterTags(IReadOnlyList<Tag> tags)
    {
        ArgumentNullException.ThrowIfNull(tags);

        var previousChecked = CheckedTagIds.ToHashSet();
        var byId = tags.ToDictionary(tag => tag.Id);
        var changed = false;

        _suppressFilterEvents = true;

        try
        {
            for (var index = FilterTags.Count - 1; index >= 0; index--)
            {
                var existing = FilterTags[index];

                if (!byId.ContainsKey(existing.Id))
                {
                    existing.PropertyChanged -= OnTagFilterItemChanged;
                    FilterTags.RemoveAt(index);

                    if (previousChecked.Contains(existing.Id))
                    {
                        changed = true;
                    }
                }
            }

            foreach (var tag in tags)
            {
                var item = FilterTags.FirstOrDefault(existing => existing.Id == tag.Id);

                if (item is null)
                {
                    item = new TagFilterItemViewModel(tag);
                    item.PropertyChanged += OnTagFilterItemChanged;
                    FilterTags.Add(item);
                }
                else
                {
                    item.Count = tag.MediaCount;
                }
            }

            var sorted = FilterTags.OrderBy(tag => tag.Name, StringComparer.CurrentCultureIgnoreCase).ToList();
            FilterTags.Clear();

            foreach (var item in sorted)
            {
                FilterTags.Add(item);
            }
        }
        finally
        {
            _suppressFilterEvents = false;
        }

        NotifyFilterState();

        if (changed && _store is not null)
        {
            _ = ReloadAsync(preserveSelection: true);
        }
    }

    /// <summary>标签分配发生变化后，更新当前显示项的标签。</summary>
    public void ApplyMediaTags(IReadOnlyDictionary<long, IReadOnlyList<Tag>> mediaTags)
    {
        foreach (var item in Items)
        {
            item.SetTags(mediaTags.TryGetValue(item.Id, out var tags) ? tags : []);
        }
    }

    /// <summary>应用文件夹树中选中的文件夹。</summary>
    public void SetFolderFilter(MediaLocationKind? locationKind, string? folder)
    {
        if (_folderKind == locationKind && string.Equals(_folder, folder, StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        _folderKind = locationKind;
        _folder = folder;
        NotifyFilterState();
        _ = ReloadAsync(preserveSelection: true);
    }

    /// <summary>从存储中重新加载当前查询。</summary>
    /// <param name="preserveSelection">保留仍在显示的项的选中状态。</param>
    /// <param name="keepScrollPosition">
    /// 即使新的排序移动了顶部那一行中的媒体，也让该行继续显示在屏幕上：视口跟随该媒体，
    /// 而不是跟随行号。用于在后台重建列表时，以免用户阅读时视图发生跳动。
    /// </param>
    /// <param name="missingProgress">
    /// 在查询新结果中的文件时调用，参数为已检查的文件数和需要检查的文件总数。调用方不希望
    /// 显示进度时传 null；在搜索框中打字不能每敲一个键就画一次进度条。
    /// </param>
    public async Task ReloadAsync(
        bool preserveSelection,
        bool keepScrollPosition = false,
        Action<int, int>? missingProgress = null)
    {
        var store = _store;

        if (store is null)
        {
            return;
        }

        var selectedIds = preserveSelection
            ? Items.Where(item => item.IsSelected).Select(item => item.Id).ToHashSet()
            : [];
        var primaryId = preserveSelection ? PrimarySelected?.Id : null;
        var scrollRow = _topRow;
        var scrollAnchorId = keepScrollPosition && TopItemIndex >= 0 && TopItemIndex < Items.Count
            ? Items[TopItemIndex].Id
            : (long?)null;

        CancelReloads();
        var generation = ++_generation;
        var cancellation = CancellationTokenSource.CreateLinkedTokenSource(_libraryToken);
        _reloadCancellation = cancellation;
        var token = cancellation.Token;

        IsLoading = true;

        try
        {
            var query = BuildQuery();
            var records = await store.QueryMediaAsync(query, token);
            var mediaTags = await store.GetAllMediaTagsAsync(token);

            if (generation != _generation || token.IsCancellationRequested || !ReferenceEquals(store, _store))
            {
                return;
            }

            var newItems = new List<MediaItemViewModel>(records.Count);

            foreach (var record in records)
            {
                var tags = mediaTags.TryGetValue(record.Id, out var itemTags) ? itemTags : [];
                newItems.Add(new MediaItemViewModel(store.Library, record, tags));
            }

            ReplaceItems(newItems, selectedIds, primaryId);
            NotifyFilterState();
            IsLoading = false;
            RequestScrollToRow(scrollRow, scrollAnchorId);

            await MarkMissingAsync(newItems, token, missingProgress);
        }
        catch (OperationCanceledException)
        {
            // 更新的查询取代了这一次。
        }
        catch (ObjectDisposedException)
        {
            // 查询运行期间资源库被关闭了。
        }
        catch (Exception exception)
        {
            ErrorOccurred?.Invoke($"读取媒体失败：{exception.Message}");
        }
        finally
        {
            if (generation == _generation)
            {
                IsLoading = false;
            }
        }
    }

    /// <summary>
    /// 以新的随机顺序排列卡片。每次点击都会重新洗牌，浏览区已经处于随机排序时也一样：重新
    /// 选中排序下拉框中同一个条目不会改变它的选中值，因此工具栏需要自己的按钮来表示
    /// “换一种顺序”。
    /// </summary>
    [RelayCommand]
    public void Shuffle()
    {
        if (IsRandomSort)
        {
            _randomSeed = NewRandomSeed();
            OnFilterChanged(debounce: false);
            return;
        }

        // 选择“随机”时也会抽取第一个种子；参见 OnSelectedSortChanged。
        SelectedSort = SortOptions.First(option => option.Field == MediaSortField.Random);
    }

    /// <summary>返回一个与当前种子不同的种子，使每次点击都会改变顺序。</summary>
    private int NewRandomSeed()
    {
        int seed;

        do
        {
            seed = Random.Shared.Next();
        }
        while (seed == _randomSeed);

        return seed;
    }

    /// <summary>一步清除搜索、评分、标签和文件夹筛选条件。</summary>
    [RelayCommand]
    public void ClearFilters()
    {
        CancelDebounce();

        _suppressFilterEvents = true;

        try
        {
            SearchText = null;
            SelectedRating = RatingOptions[0];
            SelectedTagMatch = TagMatchOptions[0];
            IsDescending = false;
            _folderKind = null;
            _folder = null;

            foreach (var tag in FilterTags)
            {
                tag.IsChecked = false;
            }
        }
        finally
        {
            _suppressFilterEvents = false;
        }

        NotifyFilterState();
        FolderResetRequested?.Invoke();
        _ = ReloadAsync(preserveSelection: true);
    }

    /// <summary>上报卡片区域的宽度，以便重新计算卡片尺寸。</summary>
    public void UpdateViewportWidth(double width)
    {
        if (!double.IsFinite(width) || width <= 0)
        {
            return;
        }

        if (Math.Abs(width - _viewportWidth) < 0.5)
        {
            return;
        }

        _viewportWidth = width;
        UpdateCardMetrics();
    }

    /// <summary>视图上报视口顶部的行，它是重建时的锚点。</summary>
    public void SetTopRow(int row) => _topRow = Math.Max(0, row);

    /// <summary>顶部行的第一张卡片在卡片列表中的索引。</summary>
    private int TopItemIndex => _topRow * _itemsPerRow;

    /// <summary>放大缩略图（每行卡片数变少）。</summary>
    public void ZoomIn() => SetItemsPerRow(BrowseZoom.Clamp(_itemsPerRow - 1), persist: true);

    /// <summary>缩小缩略图（每行卡片数变多）。</summary>
    public void ZoomOut() => SetItemsPerRow(BrowseZoom.Clamp(_itemsPerRow + 1), persist: true);

    /// <summary>处理带 Ctrl 和 Shift 修饰键的卡片点击。</summary>
    public void HandleItemClick(MediaItemViewModel item, bool control, bool shift)
    {
        if (!Items.Contains(item))
        {
            return;
        }

        _suppressSelectionEvents = true;

        try
        {
            if (shift && _selectionAnchor is not null)
            {
                var anchorIndex = Items.IndexOf(_selectionAnchor);
                var itemIndex = Items.IndexOf(item);

                if (anchorIndex < 0)
                {
                    anchorIndex = itemIndex;
                }

                if (!control)
                {
                    foreach (var candidate in Items)
                    {
                        candidate.IsSelected = false;
                    }
                }

                var start = Math.Min(anchorIndex, itemIndex);
                var end = Math.Max(anchorIndex, itemIndex);

                for (var index = start; index <= end; index++)
                {
                    Items[index].IsSelected = true;
                }

                PrimarySelected = item;
            }
            else if (control)
            {
                item.IsSelected = !item.IsSelected;
                _selectionAnchor = item;
                PrimarySelected = item.IsSelected ? item : Items.LastOrDefault(candidate => candidate.IsSelected);
            }
            else
            {
                foreach (var candidate in Items)
                {
                    candidate.IsSelected = ReferenceEquals(candidate, item);
                }

                _selectionAnchor = item;
                PrimarySelected = item;
            }
        }
        finally
        {
            _suppressSelectionEvents = false;
        }

        RaiseSelectionChanged();
    }

    /// <summary>
    /// 选中具有给定 id 的项，例如在查重窗口中要求查看其中一个视频之后。当该项不在当前结果
    /// 中时返回 false。
    /// </summary>
    public bool SelectById(long mediaId)
    {
        var item = Items.FirstOrDefault(candidate => candidate.Id == mediaId);

        if (item is null)
        {
            return false;
        }

        HandleItemClick(item, control: false, shift: false);

        var index = Items.IndexOf(item);

        if (index >= 0)
        {
            RequestScrollToRow(index / Math.Max(1, _itemsPerRow), null);
        }

        return true;
    }

    /// <summary>处理键盘导航。按键已被消费时返回 true。</summary>
    public bool HandleKey(Key key, bool control, bool shift)
    {
        if (control && key == Key.A)
        {
            SelectAll();
            return true;
        }

        if (control && key == Key.M)
        {
            if (SelectedItems.Count > 0)
            {
                MoveRequested?.Invoke(this, EventArgs.Empty);
                return true;
            }

            return false;
        }

        if (key == Key.F2)
        {
            if (SelectedItems.Count > 0)
            {
                RenameRequested?.Invoke(this, EventArgs.Empty);
                return true;
            }

            return false;
        }

        if (key == Key.Enter)
        {
            if (PrimarySelected is { } selected)
            {
                OpenRequested?.Invoke(this, selected);
                return true;
            }

            return false;
        }

        if (key == Key.Delete)
        {
            if (SelectedItems.Count > 0)
            {
                RemoveRequested?.Invoke(this, EventArgs.Empty);
                return true;
            }

            return false;
        }

        if (Items.Count == 0)
        {
            return false;
        }

        var currentIndex = PrimarySelected is null ? -1 : Items.IndexOf(PrimarySelected);
        var page = Math.Max(1, _itemsPerRow * 5);
        int targetIndex;

        switch (key)
        {
            case Key.Left:
                targetIndex = currentIndex < 0 ? 0 : Math.Max(0, currentIndex - 1);
                break;
            case Key.Right:
                targetIndex = currentIndex < 0 ? 0 : Math.Min(Items.Count - 1, currentIndex + 1);
                break;
            case Key.Up:
                targetIndex = currentIndex < 0 ? 0 : Math.Max(0, currentIndex - _itemsPerRow);
                break;
            case Key.Down:
                targetIndex = currentIndex < 0
                    ? 0
                    : Math.Min(Items.Count - 1, currentIndex + _itemsPerRow);
                break;
            case Key.Home:
                targetIndex = 0;
                break;
            case Key.End:
                targetIndex = Items.Count - 1;
                break;
            case Key.PageUp:
                targetIndex = currentIndex < 0 ? 0 : Math.Max(0, currentIndex - page);
                break;
            case Key.PageDown:
                targetIndex = currentIndex < 0
                    ? 0
                    : Math.Min(Items.Count - 1, currentIndex + page);
                break;
            default:
                return false;
        }

        SelectIndex(targetIndex, shift, control);
        return true;
    }

    /// <summary>
    /// 处理从应用外部（例如 Explorer）拖入的文件：受支持的文件会通过 <see cref="ImportRequested"/>
    /// 上报。拖放被接受时返回 true。
    /// </summary>
    public bool HandleDrop(IEnumerable<string?>? droppedPaths)
    {
        if (!HasLibrary)
        {
            return false;
        }

        var accepted = BrowseDropRules.AcceptedPaths(droppedPaths);

        if (accepted.Count == 0)
        {
            return false;
        }

        ImportRequested?.Invoke(this, accepted);
        return true;
    }

    /// <summary>选中当前所有可见项。</summary>
    public void SelectAll()
    {
        _suppressSelectionEvents = true;

        try
        {
            foreach (var item in Items)
            {
                item.IsSelected = true;
            }

            PrimarySelected ??= Items.FirstOrDefault();
            _selectionAnchor ??= PrimarySelected;
        }
        finally
        {
            _suppressSelectionEvents = false;
        }

        RaiseSelectionChanged();
    }

    /// <summary>卡片被实例化时开始加载缩略图。</summary>
    public void RequestThumbnail(MediaItemViewModel item)
    {
        if (_store is null || item.IsMissing || item.Thumbnail is not null || _thumbnailRequests.ContainsKey(item))
        {
            return;
        }

        var cancellation = CancellationTokenSource.CreateLinkedTokenSource(_libraryToken);
        _thumbnailRequests[item] = cancellation;
        _ = LoadThumbnailAsync(item, cancellation);
    }

    /// <summary>卡片被虚拟化移除时取消并释放缩略图。</summary>
    public void ReleaseThumbnail(MediaItemViewModel item)
    {
        if (_thumbnailRequests.Remove(item, out var cancellation))
        {
            cancellation.Cancel();
            cancellation.Dispose();
        }

        item.Thumbnail = null;
    }

    partial void OnSearchTextChanged(string? value) => OnFilterChanged(debounce: true);

    partial void OnSelectedRatingChanged(RatingFilterOption value) => OnFilterChanged(debounce: false);

    partial void OnSelectedSortChanged(SortOption value)
    {
        if (value.Field == MediaSortField.Random)
        {
            // 在列表中选择“随机”会要求换一种顺序；工具栏按钮则覆盖“随机”已经是选中项、
            // 列表完全不上报变化的情况。
            _randomSeed = NewRandomSeed();
        }

        OnPropertyChanged(nameof(IsRandomSort));
        OnFilterChanged(debounce: false);
    }

    partial void OnSelectedTagMatchChanged(TagMatchOption value) => OnFilterChanged(debounce: false);

    partial void OnIsDescendingChanged(bool value) => OnFilterChanged(debounce: false);

    partial void OnResultCountChanged(int value)
    {
        OnPropertyChanged(nameof(ResultCountText));
        OnPropertyChanged(nameof(IsEmptyResult));
        OnPropertyChanged(nameof(IsEmptyLibrary));
    }

    partial void OnIsLoadingChanged(bool value)
    {
        OnPropertyChanged(nameof(IsEmptyResult));
        OnPropertyChanged(nameof(IsEmptyLibrary));
    }

    private void OnFilterChanged(bool debounce)
    {
        if (_suppressFilterEvents)
        {
            return;
        }

        NotifyFilterState();
        CancelDebounce();

        if (_store is null)
        {
            return;
        }

        if (!debounce)
        {
            _ = ReloadAsync(preserveSelection: true);
            return;
        }

        var cancellation = CancellationTokenSource.CreateLinkedTokenSource(_libraryToken);
        _debounceCancellation = cancellation;
        _ = DebounceAndReloadAsync(cancellation.Token);
    }

    private async Task DebounceAndReloadAsync(CancellationToken token)
    {
        try
        {
            await Task.Delay(SearchDebounceMilliseconds, token);

            if (!token.IsCancellationRequested)
            {
                await ReloadAsync(preserveSelection: true);
            }
        }
        catch (OperationCanceledException)
        {
            // 这次的请求被新的按键输入取代了。
        }
    }

    private void OnTagFilterItemChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(TagFilterItemViewModel.IsChecked) && !_suppressFilterEvents)
        {
            OnFilterChanged(debounce: false);
        }
    }

    private void SelectIndex(int index, bool shift, bool control)
    {
        if (index < 0 || index >= Items.Count)
        {
            return;
        }

        var target = Items[index];
        HandleItemClick(target, control, shift);
    }

    private void ReplaceItems(
        IReadOnlyList<MediaItemViewModel> newItems,
        IReadOnlySet<long> selectedIds,
        long? primaryId)
    {
        UnsubscribeItems();
        CancelThumbnailRequests();
        Items.Clear();
        _selectionAnchor = null;
        PrimarySelected = null;

        foreach (var item in newItems)
        {
            item.IsSelected = selectedIds.Contains(item.Id);
            item.PropertyChanged += OnItemPropertyChanged;
            Items.Add(item);

            if (primaryId is { } id && item.Id == id && item.IsSelected)
            {
                PrimarySelected = item;
            }
        }

        if (PrimarySelected is null)
        {
            PrimarySelected = newItems.FirstOrDefault(item => item.IsSelected);
        }

        if (PrimarySelected is not null)
        {
            _selectionAnchor = PrimarySelected;
        }

        ResultCount = Items.Count;
        RebuildRows();
        RaiseSelectionChanged();
    }

    private void ClearItems()
    {
        UnsubscribeItems();
        Items.Clear();

        if (Rows.Count > 0)
        {
            Rows = [];
            OnPropertyChanged(nameof(Rows));
        }
    }

    private void UnsubscribeItems()
    {
        foreach (var item in Items)
        {
            item.PropertyChanged -= OnItemPropertyChanged;
        }
    }

    private void OnItemPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName != nameof(MediaItemViewModel.IsSelected) || _suppressSelectionEvents)
        {
            return;
        }

        RaiseSelectionChanged();
    }

    private void RaiseSelectionChanged() =>
        SelectionChanged?.Invoke(this, EventArgs.Empty);

    private void RebuildRows()
    {
        // 行列表是一次性整体替换的，而不是逐项填充：否则每次 Add 都会通知虚拟化面板，
        // 而大型资源库会产生数千行。
        var rows = new ObservableCollection<MediaRowViewModel>();

        if (Items.Count > 0)
        {
            var rowItems = new List<MediaItemViewModel>(_itemsPerRow);

            foreach (var item in Items)
            {
                rowItems.Add(item);

                if (rowItems.Count == _itemsPerRow)
                {
                    rows.Add(new MediaRowViewModel(rowItems.ToArray()));
                    rowItems.Clear();
                }
            }

            if (rowItems.Count > 0)
            {
                rows.Add(new MediaRowViewModel(rowItems.ToArray()));
            }
        }

        Rows = rows;
        OnPropertyChanged(nameof(Rows));
    }

    private void SetItemsPerRow(int value, bool persist)
    {
        value = BrowseZoom.Clamp(value);

        if (value == _itemsPerRow)
        {
            return;
        }

        var topItemIndex = TopItemIndex;
        var topItem = topItemIndex >= 0 && topItemIndex < Items.Count ? Items[topItemIndex] : null;

        _itemsPerRow = value;

        OnPropertyChanged(nameof(ItemsPerRow));
        OnPropertyChanged(nameof(ZoomSliderValue));
        OnPropertyChanged(nameof(ZoomLabel));

        UpdateCardMetrics();
        RebuildRows();

        if (persist)
        {
            _settings.Current.ItemsPerRow = value;

            try
            {
                _settings.Save();
            }
            catch (Exception)
            {
                // 设置无法写入时，缩放仍会在本次会话中生效。
            }
        }

        if (topItem is not null)
        {
            // 每行的卡片数变了，因此必须重新计算该卡片所在的行。
            var row = Items.IndexOf(topItem);

            if (row >= 0)
            {
                ScrollToRowRequested?.Invoke(row / _itemsPerRow);
            }
        }
    }

    /// <summary>
    /// 请求视图在重建后把某一行放回顶部。当重新加载是跟随某张卡片进行的，这里的行就是该卡片
    /// 最终所在的行，因此重新排序后的列表仍会显示这张卡片；否则视口停留在原来的行上，这正是
    /// 删除或重命名所需的。
    /// </summary>
    private void RequestScrollToRow(int scrollRow, long? scrollAnchorId)
    {
        if (Rows.Count == 0)
        {
            return;
        }

        var row = scrollRow;

        if (scrollAnchorId is { } anchorId)
        {
            // 重新加载后项都是新对象，因此按 id 查找锚点。
            for (var index = 0; index < Items.Count; index++)
            {
                if (Items[index].Id == anchorId)
                {
                    row = index / _itemsPerRow;
                    break;
                }
            }
        }

        ScrollToRowRequested?.Invoke(Math.Max(0, row));
    }

    private void UpdateCardMetrics()
    {
        // 每张卡片都带一个 CardGap 的右边距，最后一张也不例外，因此一整行的宽度是
        // ItemsPerRow * (CardWidth + CardGap)；卡片必须能放进视口内，否则最右侧的卡片会被裁掉。
        // 卡片宽度没有上限：行宽随浏览区一起增长，这样右侧不会留下空白。
        var width = _viewportWidth <= 0
            ? MinCardWidth
            : (_viewportWidth - (CardGap * _itemsPerRow)) / _itemsPerRow;

        CardWidth = Math.Max(MinCardWidth, Math.Floor(width));
        ThumbnailHeight = Math.Round(CardWidth * 9 / 16);
        CardHeight = ThumbnailHeight + TextAreaHeight;
        RowHeight = CardHeight + CardGap;
    }

    private MediaQuery BuildQuery() => new()
    {
        LocationKind = _folderKind,
        Folder = _folderKind is null ? null : _folder,
        // 选中一个文件夹时显示直接存放在其中的媒体；子文件夹在文件夹树中是独立的条目，
        // 不包含在内。
        IncludeSubfolders = false,
        UnratedOnly = SelectedRating.Value == -1,
        MinRating = SelectedRating.Value >= 1 ? SelectedRating.Value : null,
        TagIds = CheckedTagIds,
        TagMatch = SelectedTagMatch.Mode,
        SearchText = string.IsNullOrWhiteSpace(SearchText) ? null : SearchText.Trim(),
        SortField = SelectedSort.Field,
        SortDirection = IsDescending ? SortDirection.Descending : SortDirection.Ascending,
        RandomSeed = _randomSeed
    };

    private async Task LoadThumbnailAsync(MediaItemViewModel item, CancellationTokenSource cancellation)
    {
        try
        {
            var store = _store;

            if (store is null)
            {
                return;
            }

            var image = await _thumbnailLoader.LoadAsync(store.Library, item.Record, cancellation.Token);

            if (!cancellation.IsCancellationRequested && !item.IsMissing && Items.Contains(item))
            {
                item.Thumbnail = image;
            }
        }
        catch (OperationCanceledException)
        {
            // 卡片被虚拟化移除，或资源库已关闭。
        }
        finally
        {
            if (_thumbnailRequests.TryGetValue(item, out var registered) && ReferenceEquals(registered, cancellation))
            {
                _thumbnailRequests.Remove(item);
            }

            cancellation.Dispose();
        }
    }

    private async Task MarkMissingAsync(
        IReadOnlyList<MediaItemViewModel> items,
        CancellationToken token,
        Action<int, int>? missingProgress = null)
    {
        // 每个文件每次会话只询问一次。只有文件被修改、移动或删除时答案才会改变，否则每次
        // 重新加载（在搜索框中敲一个键、换一种排序）都会向卡片同样要读取的磁盘排队数千个
        // 元数据查询。
        var pending = new List<MediaItemViewModel>();

        foreach (var item in items)
        {
            if (!_verifiedPaths.Contains(VerificationKey(item)))
            {
                pending.Add(item);
            }
        }

        if (pending.Count == 0)
        {
            return;
        }

        var verified = new List<string>(pending.Count);

        missingProgress?.Invoke(0, pending.Count);

        try
        {
            // 小块处理让后台扫描保持短暂：新的查询或关闭资源库会在两块之间停下它，而不必
            // 等待整个资源库的文件。
            for (var offset = 0; offset < pending.Count; offset += MissingCheckChunkSize)
            {
                token.ThrowIfCancellationRequested();

                var chunk = pending.GetRange(
                    offset,
                    Math.Min(MissingCheckChunkSize, pending.Count - offset));

                var results = await Task.Run(
                        () => chunk
                            .Select(item => (Item: item, Exists: File.Exists(item.FilePath)))
                            .ToList(),
                        token)
                    .ConfigureAwait(true);

                if (token.IsCancellationRequested)
                {
                    return;
                }

                foreach (var (item, exists) in results)
                {
                    item.IsMissing = !exists;
                    verified.Add(VerificationKey(item));
                }

                missingProgress?.Invoke(offset + chunk.Count, pending.Count);
            }
        }
        catch (OperationCanceledException)
        {
            // 已被更新的查询取代。
        }
        catch (Exception)
        {
            // 缺失文件检测是尽力而为的；记录仍然保持可见。
        }
        finally
        {
            foreach (var key in verified)
            {
                _verifiedPaths.Add(key);
            }
        }
    }

    /// <summary>标识一条记录对应的文件，与它所属的资源库无关。</summary>
    private static string VerificationKey(MediaItemViewModel item) =>
        $"{(int)item.Record.LocationKind}:{item.Record.StoredPath}";

    private void ResetForLibrary()
    {
        CancelReloads();
        CancelDebounce();
        CancelThumbnailRequests();
        ClearItems();

        _suppressFilterEvents = true;

        try
        {
            SearchText = null;
            SelectedSort = SortOptions[0];
            SelectedRating = RatingOptions[0];
            SelectedTagMatch = TagMatchOptions[0];
            IsDescending = false;
            _folderKind = null;
            _folder = null;
            _selectionAnchor = null;

            foreach (var tag in FilterTags)
            {
                tag.PropertyChanged -= OnTagFilterItemChanged;
            }

            FilterTags.Clear();
        }
        finally
        {
            _suppressFilterEvents = false;
        }

        PrimarySelected = null;
        ResultCount = 0;
        _topRow = 0;
        NotifyFilterState();
    }

    private void CancelReloads()
    {
        if (_reloadCancellation is null)
        {
            return;
        }

        _reloadCancellation.Cancel();
        _reloadCancellation.Dispose();
        _reloadCancellation = null;
    }

    private void CancelDebounce()
    {
        if (_debounceCancellation is null)
        {
            return;
        }

        _debounceCancellation.Cancel();
        _debounceCancellation.Dispose();
        _debounceCancellation = null;
    }

    private void CancelThumbnailRequests()
    {
        foreach (var cancellation in _thumbnailRequests.Values)
        {
            cancellation.Cancel();
            cancellation.Dispose();
        }

        _thumbnailRequests.Clear();
    }

    private void NotifyFilterState()
    {
        OnPropertyChanged(nameof(HasFilters));
        OnPropertyChanged(nameof(TagFilterSummary));
        OnPropertyChanged(nameof(EmptyMessage));
        OnPropertyChanged(nameof(DropTargetLabel));
    }
}
