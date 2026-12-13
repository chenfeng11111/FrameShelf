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
/// The media browser: query filters, the virtualized row list, selection, zoom and thumbnails.
/// The view forwards user gestures here and only renders the collections exposed by this class.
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

    /// <summary>Seed of the shuffled order while <see cref="MediaSortField.Random"/> is selected.</summary>
    private int _randomSeed = Random.Shared.Next();

    /// <summary>First row of the viewport, as reported by the view; the anchor for every rebuild.</summary>
    private int _topRow;
    private double _viewportWidth;
    private bool _suppressFilterEvents;
    private bool _suppressSelectionEvents;

    /// <summary>Creates the browser with the given thumbnail loader and persisted zoom level.</summary>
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

    /// <summary>Raised whenever the set of selected items or the primary selection changes.</summary>
    public event EventHandler? SelectionChanged;

    /// <summary>Raised when Enter or a double click asks to open a media file.</summary>
    public event EventHandler<MediaItemViewModel>? OpenRequested;

    /// <summary>Raised when Delete asks to remove the selection from the library.</summary>
    public event EventHandler? RemoveRequested;

    /// <summary>Raised when Ctrl+M asks to move the selection into another folder.</summary>
    public event EventHandler? MoveRequested;

    /// <summary>Raised when F2 asks to rename the primary selection.</summary>
    public event EventHandler<MediaItemViewModel>? RenameRequested;

    /// <summary>Raised when files or folders were dropped onto the browser and have to be imported.</summary>
    public event EventHandler<IReadOnlyList<string>>? ImportRequested;

    /// <summary>
    /// Raised after the row list was rebuilt, with the row that has to sit at the top of the viewport.
    /// The rebuild drops every container, and while the new rows are measured WPF briefly counts a
    /// taller viewport, so it clamps the offset to a smaller maximum; the scroll position has to be
    /// applied again afterwards or a list scrolled near its end steps forward by a row or two.
    /// </summary>
    public event Action<int>? ScrollToRowRequested;

    /// <summary>Raised when "清除筛选" also needs the folder tree to return to its root.</summary>
    public event Action? FolderResetRequested;

    /// <summary>Reports a recoverable loading error so the main view model can put it in the status bar.</summary>
    public event Action<string>? ErrorOccurred;

    /// <summary>The flat list of media cards.</summary>
    public ObservableCollection<MediaItemViewModel> Items { get; } = [];

    /// <summary>Rows of up to <see cref="ItemsPerRow"/> cards, bound to the virtualized outer list.</summary>
    public ObservableCollection<MediaRowViewModel> Rows { get; private set; } = [];

    /// <summary>Check boxes of the tag filter popup.</summary>
    public ObservableCollection<TagFilterItemViewModel> FilterTags { get; } = [];

    public IReadOnlyList<SortOption> SortOptions { get; }

    public IReadOnlyList<RatingFilterOption> RatingOptions { get; }

    public IReadOnlyList<TagMatchOption> TagMatchOptions { get; }

    /// <summary>True while the cards are shuffled; the ascending/descending choice does not apply then.</summary>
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

    /// <summary>True while a library is open and the browser shows its media.</summary>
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

    /// <summary>Cards per row, 2 (largest) through 10 (smallest).</summary>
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

    /// <summary>True when a library is open but the current query matches nothing.</summary>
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
    /// The folder the import dialog will offer for a drop of external files: the one selected in the
    /// tree, like the import button does. Referenced folders are not import targets, so they fall
    /// back to the library root. The user still picks copy, move or reference in the dialog.
    /// </summary>
    public string DropTargetLabel =>
        _folderKind is MediaLocationKind.Library && !string.IsNullOrEmpty(_folder)
            ? $"默认目标文件夹：{_folder}"
            : "默认目标文件夹：资源库根目录";

    /// <summary>Largest value of the zoom slider, which shows the smallest cards.</summary>
    public double ZoomSliderMaximum => BrowseZoom.MaxItemsPerRow - BrowseZoom.MinItemsPerRow;

    /// <summary>Selection slider value: 0 shows ten per row, 8 shows two per row.</summary>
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

    /// <summary>The selected items in display order.</summary>
    public IReadOnlyList<MediaItemViewModel> SelectedItems =>
        Items.Where(item => item.IsSelected).ToList();

    /// <summary>
    /// The filter and sort currently shown. Background work uses it to handle the media on screen
    /// before the rest of the library.
    /// </summary>
    public MediaQuery CurrentQuery => BuildQuery();

    private IReadOnlyList<long> CheckedTagIds =>
        FilterTags.Where(tag => tag.IsChecked).Select(tag => tag.Id).ToList();

    /// <summary>Binds the browser to a library store and resets all filters.</summary>
    public void Attach(ILibraryStore store, CancellationToken libraryToken)
    {
        _store = store ?? throw new ArgumentNullException(nameof(store));
        _libraryToken = libraryToken;
        _verifiedPaths.Clear();
        HasLibrary = true;
        ResetForLibrary();
    }

    /// <summary>Forgets which files were already checked, so the next reload looks at the disk again.</summary>
    public void ClearFileVerification() => _verifiedPaths.Clear();

    /// <summary>Cancels pending work and clears the browser when the library closes.</summary>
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

    /// <summary>Replaces the tag filter list, preserving checked tags that still exist.</summary>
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

    /// <summary>Updates the tags of the currently displayed items after a tag assignment changed.</summary>
    public void ApplyMediaTags(IReadOnlyDictionary<long, IReadOnlyList<Tag>> mediaTags)
    {
        foreach (var item in Items)
        {
            item.SetTags(mediaTags.TryGetValue(item.Id, out var tags) ? tags : []);
        }
    }

    /// <summary>Applies the folder selection of the tree.</summary>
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

    /// <summary>Reloads the current query from the store.</summary>
    /// <param name="preserveSelection">Keeps the selection of the items that are still shown.</param>
    /// <param name="keepScrollPosition">
    /// Keeps the row shown at the top on screen even when the new order moved the media it holds:
    /// the viewport follows that media instead of the row number. Used when the list is rebuilt in
    /// the background, so that the view does not jump while the user is reading it.
    /// </param>
    /// <param name="missingProgress">
    /// Called with the number of files checked so far and the number that had to be checked, while
    /// the files of the new result are asked about. Null when the caller does not want to show it;
    /// typing in the search box must not paint a progress bar for every keystroke.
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
            // A newer query superseded this one.
        }
        catch (ObjectDisposedException)
        {
            // The library was closed while the query was running.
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
    /// Puts the cards in a new random order. Every click reshuffles, also once the browser is already
    /// sorted randomly: re-picking the same entry of the sort combo box does not change its
    /// selection, so the toolbar needs its own button for "another order, please".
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

        // Selecting 随机 also draws its first seed; see OnSelectedSortChanged.
        SelectedSort = SortOptions.First(option => option.Field == MediaSortField.Random);
    }

    /// <summary>Returns a seed that differs from the current one, so every click changes the order.</summary>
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

    /// <summary>Clears the search, rating, tag and folder filters in one step.</summary>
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

    /// <summary>Reports the width of the card area so that card sizes can be recomputed.</summary>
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

    /// <summary>The view reports the row at the top of the viewport, which is the anchor of a rebuild.</summary>
    public void SetTopRow(int row) => _topRow = Math.Max(0, row);

    /// <summary>Card index of the first card of the row shown at the top.</summary>
    private int TopItemIndex => _topRow * _itemsPerRow;

    /// <summary>Makes the thumbnails larger (fewer cards per row).</summary>
    public void ZoomIn() => SetItemsPerRow(BrowseZoom.Clamp(_itemsPerRow - 1), persist: true);

    /// <summary>Makes the thumbnails smaller (more cards per row).</summary>
    public void ZoomOut() => SetItemsPerRow(BrowseZoom.Clamp(_itemsPerRow + 1), persist: true);

    /// <summary>Handles a card click with the Ctrl and Shift modifiers.</summary>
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
    /// Selects the item with the given id, for example after the duplicate window asked to show one
    /// of its videos. Returns false when the item is not part of the current result.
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

    /// <summary>Handles keyboard navigation. Returns true when the key was consumed.</summary>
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
            if (PrimarySelected is { } selected)
            {
                RenameRequested?.Invoke(this, selected);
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
    /// Handles files dropped from outside the application, e.g. from Explorer: the supported ones
    /// are reported through <see cref="ImportRequested"/>. Returns true when the drop was taken.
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

    /// <summary>Selects every currently visible item.</summary>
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

    /// <summary>Starts loading a thumbnail when a card is realized.</summary>
    public void RequestThumbnail(MediaItemViewModel item)
    {
        if (_store is null || item.Thumbnail is not null || _thumbnailRequests.ContainsKey(item))
        {
            return;
        }

        var cancellation = CancellationTokenSource.CreateLinkedTokenSource(_libraryToken);
        _thumbnailRequests[item] = cancellation;
        _ = LoadThumbnailAsync(item, cancellation);
    }

    /// <summary>Cancels and releases the thumbnail when a card is virtualized away.</summary>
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
            // Choosing 随机 in the list asks for a fresh order; the toolbar button covers the case
            // where 随机 is already the selected entry and the list reports no change at all.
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
            // A newer keystroke replaced this request.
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
        // The row list is replaced in one step rather than filled item by item: every Add would
        // otherwise notify the virtualizing panel, and a large library produces thousands of rows.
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
                // The zoom still applies for this session when settings cannot be written.
            }
        }

        if (topItem is not null)
        {
            // The number of cards per row changed, so the row of that card has to be computed again.
            var row = Items.IndexOf(topItem);

            if (row >= 0)
            {
                ScrollToRowRequested?.Invoke(row / _itemsPerRow);
            }
        }
    }

    /// <summary>
    /// Asks the view to put a row back on top after a rebuild. When the reload followed a card, the
    /// row is the one that card ended up in, so a re-sorted list keeps showing that card; otherwise
    /// the viewport stays on the row it was on, which is what a delete or a rename has to do.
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
            // The items are new objects after a reload, so the anchor is looked up by id.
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
        // Every card carries a CardGap right margin, including the last one, so a full row is
        // ItemsPerRow * (CardWidth + CardGap) wide; the cards have to fit that inside the viewport
        // or the rightmost card is clipped. There is no upper bound on the card width: the row
        // grows with the browser so that no empty space is left on the right.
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
        // Selecting a folder shows the media stored directly in it; subfolders are separate
        // entries in the folder tree and are not included.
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

            if (!cancellation.IsCancellationRequested && Items.Contains(item))
            {
                item.Thumbnail = image;
            }
        }
        catch (OperationCanceledException)
        {
            // The card was virtualized away or the library closed.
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
        // Each file is asked about once per session. The answer only changes when the file is modified,
        // moved or deleted, and every reload — a keystroke in the search box, a new sort order — would
        // otherwise queue thousands of metadata queries at the disk the cards also read from.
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
            // Small chunks keep the background sweep short: a new query or a closing library stops it
            // between two chunks instead of waiting for a whole library of files.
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
            // Replaced by a newer query.
        }
        catch (Exception)
        {
            // Missing-file detection is best effort; the records stay visible.
        }
        finally
        {
            foreach (var key in verified)
            {
                _verifiedPaths.Add(key);
            }
        }
    }

    /// <summary>Identifies the file of a record independently of the library it belongs to.</summary>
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
