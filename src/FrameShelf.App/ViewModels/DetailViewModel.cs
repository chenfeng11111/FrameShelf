using System.Collections.ObjectModel;
using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 右下角面板：所选媒体项的文件信息、元数据、评分和标签。评分与标签的更改会应用到每一个
/// 选中项；标签通过选择框弹窗添加，并可从标签块列表中移除。
/// </summary>
public partial class DetailViewModel : ObservableObject
{
    private const string UnknownText = "—";
    private const string LoadingText = "读取中…";

    private readonly MainViewModel _owner;
    private readonly IMetadataService _metadataService;
    private readonly List<MediaItemViewModel> _selected = [];
    private IReadOnlyList<Tag> _libraryTags = [];
    private IReadOnlyList<TagGroup> _libraryTagGroups = [];
    private CancellationTokenSource? _metadataCancellation;

    /// <summary>创建详情面板。</summary>
    public DetailViewModel(MainViewModel owner, IMetadataService metadataService)
    {
        _owner = owner ?? throw new ArgumentNullException(nameof(owner));
        _metadataService = metadataService ?? throw new ArgumentNullException(nameof(metadataService));

        for (var value = 1; value <= 5; value++)
        {
            Stars.Add(new StarViewModel(value));
        }

        _ratingNote = RatingNoteRules.Normalize(_owner.Settings.RatingNote);
    }

    /// <summary>某个媒体项的元数据读取或提取完成后引发，供预览面板刷新时长。</summary>
    public event Action<long, MediaMetadata?>? MetadataResolved;

    /// <summary>当前选中项的标签，以可逐个移除的标签块形式显示。</summary>
    public ObservableCollection<TagAssignmentViewModel> AssignedTags { get; } = [];

    public ObservableCollection<StarViewModel> Stars { get; } = [];

    [ObservableProperty]
    private MediaItemViewModel? _primary;

    [ObservableProperty]
    private int _selectionCount;

    [ObservableProperty]
    private bool _isMetadataLoading;

    [ObservableProperty]
    private string _fileNameText = UnknownText;

    [ObservableProperty]
    private string _kindText = UnknownText;

    [ObservableProperty]
    private string _sizeText = UnknownText;

    [ObservableProperty]
    private string _lastWriteTimeText = UnknownText;

    [ObservableProperty]
    private string _extensionText = UnknownText;

    [ObservableProperty]
    private string _filePathText = UnknownText;

    [ObservableProperty]
    private string _locationText = UnknownText;

    [ObservableProperty]
    private string _folderText = UnknownText;

    [ObservableProperty]
    private string _resolutionText = UnknownText;

    [ObservableProperty]
    private string _durationText = UnknownText;

    [ObservableProperty]
    private string _videoCodecText = UnknownText;

    [ObservableProperty]
    private string _audioCodecText = UnknownText;

    [ObservableProperty]
    private string _bitrateText = UnknownText;

    [ObservableProperty]
    private string _frameRateText = UnknownText;

    public bool HasSelection => SelectionCount > 0;

    public bool HasSingleSelection => SelectionCount == 1 && Primary is not null;

    public bool HasMultipleSelection => SelectionCount > 1;

    /// <summary>
    /// 为 true 时，文件夹树可以显示选中项所在的文件夹。直接存放在资源库根目录中的文件没有
    /// 自己的节点，因此没有可跳转的位置。
    /// </summary>
    public bool CanRevealInFolder => Primary is { } primary && RevealRules.CanReveal(primary.Record);

    /// <summary>为 true 时，主选中项是视频；用于控制仅视频才显示的元数据行。</summary>
    public bool IsVideo => Primary?.Kind == MediaKind.Video;

    /// <summary>元数据列标题：“视频信息”或“图片信息”。</summary>
    public string MetadataTitle => IsVideo ? "视频信息" : "图片信息";

    public string SelectionSummary => SelectionCount switch
    {
        0 => "未选择媒体",
        1 => Primary?.FileName ?? "未选择媒体",
        _ => $"已选择 {SelectionCount} 项"
    };

    public string RatingSummary => Primary?.Rating is > 0 and var rating
        ? $"{rating} 星"
        : "未评分";

    /// <summary>应用唯一的评分备注，显示在备注按钮的提示中。</summary>
    [ObservableProperty]
    private string _ratingNote = string.Empty;

    public bool HasRatingNote => RatingNote.Length > 0;

    /// <summary>备注按钮悬停时显示的内容：备注本身，没有备注时显示提示。</summary>
    public string RatingNoteToolTip => HasRatingNote
        ? RatingNote
        : "暂无评分备注，点击添加";

    public bool HasTags => _libraryTags.Count > 0;

    public bool ShowTagHint => _libraryTags.Count == 0;

    /// <summary>为 true 时，当前选中项至少带有一个标签。</summary>
    public bool HasAssignedTags => AssignedTags.Count > 0;

    /// <summary>为 true 时，标签已存在，但还没有任何一个附加到选中项上。</summary>
    public bool ShowNoAssignedTagsHint => HasSelection && HasTags && AssignedTags.Count == 0;

    /// <summary>替换详情面板所显示的选中项。</summary>
    public void UpdateSelection(
        IReadOnlyList<MediaItemViewModel> selected,
        MediaItemViewModel? primary)
    {
        var previousId = Primary?.Id;

        _selected.Clear();
        _selected.AddRange(selected);

        SelectionCount = selected.Count;
        Primary = selected.Count > 0 ? primary ?? selected[0] : null;

        if (selected.Count == 1 && Primary is not null)
        {
            UpdateFileInfo(Primary);

            // 读取时长期间，浏览区会在后台重新排序；同一个媒体再次传入时，面板不能每次都
            // 退回到“读取中…”。
            _ = LoadMetadataAsync(Primary, keepCurrentText: Primary.Id == previousId);
        }
        else
        {
            CancelMetadataLoad();
            ClearFileInfo();
            SetMetadataText(UnknownText);
        }

        UpdateStars();
        RebuildAssignedTags();
        AddTagsCommand.NotifyCanExecuteChanged();
        NotifyComputedProperties();
    }

    /// <summary>
    /// 替换资源库的标签字典（以及组织这些标签的分组），供向选中项添加标签时使用。
    /// </summary>
    public void SetLibraryTags(IReadOnlyList<Tag> tags, IReadOnlyList<TagGroup>? tagGroups = null)
    {
        _libraryTags = tags ?? [];
        _libraryTagGroups = tagGroups ?? [];

        OnPropertyChanged(nameof(HasTags));
        OnPropertyChanged(nameof(ShowTagHint));
        RebuildAssignedTags();
        AddTagsCommand.NotifyCanExecuteChanged();
    }

    /// <summary>资源库关闭时清空面板。</summary>
    public void Reset()
    {
        CancelMetadataLoad();
        _selected.Clear();
        _libraryTags = [];
        _libraryTagGroups = [];
        SelectedCountReset();
        ClearFileInfo();
        SetMetadataText(UnknownText);
        UpdateStars();
        AssignedTags.Clear();
        NotifyTagPanelState();
        AddTagsCommand.NotifyCanExecuteChanged();
        NotifyComputedProperties();
    }

    /// <summary>
    /// 把浏览区和文件夹树切换到所选媒体所在的文件夹，以便浏览在“全部媒体”或搜索结果中找到的
    /// 文件的同级文件。当前的筛选条件（搜索、评分、标签）保持不变：该项仍然可见，工具栏的
    /// “清除筛选”会回到整个资源库。
    /// </summary>
    [RelayCommand(CanExecute = nameof(CanRevealInFolder))]
    private async Task RevealInFolderAsync()
    {
        if (Primary?.Record is not { } record)
        {
            return;
        }

        // 正在进行的移动或移除操作已经在改写资源库；此时重新加载浏览区会显示移动进行到一半的
        // 状态，并会与文件夹树选择的文件夹相互冲突。
        if (_owner.IsBusy)
        {
            _owner.SetStatus("上一个操作还在进行，请稍后再定位到文件夹。");
            return;
        }

        await _owner.RevealInBrowserAsync(record);
    }

    /// <summary>设置每个选中项的评分；再次点击当前评分值会清除评分。</summary>
    [RelayCommand]
    private async Task SetRatingAsync(int value)
    {
        var store = _owner.Store;

        if (store is null || _selected.Count == 0)
        {
            return;
        }

        var currentRating = Primary?.Rating ?? 0;
        var target = currentRating == value ? 0 : Math.Clamp(value, 0, 5);

        try
        {
            await store.SetRatingAsync(_selected.Select(item => item.Id).ToList(), target);

            foreach (var item in _selected)
            {
                item.Rating = target;
            }

            UpdateStars();
            NotifyComputedProperties();
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"设置评分失败：{exception.Message}");
        }
    }

    /// <summary>
    /// 打开备注弹窗，并把编辑后的备注保存到应用设置中。该备注是全局的：它不附属于选中项，
    /// 也不附属于当前打开的资源库。
    /// </summary>
    [RelayCommand]
    private void EditRatingNote()
    {
        var edited = _owner.Dialogs.PromptRatingNote(RatingNote);

        if (edited is null)
        {
            return;
        }

        var note = RatingNoteRules.Normalize(edited);

        RatingNote = note;
        _owner.Settings.RatingNote = note;
        _owner.PersistSettings();
        _owner.SetStatus(note.Length == 0 ? "已清除评分备注。" : "已保存评分备注。");
    }

    private void SelectedCountReset()
    {
        SelectionCount = 0;
        Primary = null;
    }

    private void NotifyComputedProperties()
    {
        OnPropertyChanged(nameof(HasSelection));
        OnPropertyChanged(nameof(HasSingleSelection));
        OnPropertyChanged(nameof(HasMultipleSelection));
        OnPropertyChanged(nameof(IsVideo));
        OnPropertyChanged(nameof(MetadataTitle));
        OnPropertyChanged(nameof(SelectionSummary));
        OnPropertyChanged(nameof(CanRevealInFolder));
        RevealInFolderCommand.NotifyCanExecuteChanged();
    }

    private void UpdateFileInfo(MediaItemViewModel item)
    {
        FileNameText = item.FileName;
        KindText = item.KindLabel;
        SizeText = item.SizeText;
        LastWriteTimeText = item.LastWriteTimeText;
        ExtensionText = item.Extension;
        FilePathText = item.FilePath;
        LocationText = item.LocationLabel;
        FolderText = RevealRules.FolderLabel(item.Record);
    }

    private void ClearFileInfo()
    {
        FileNameText = UnknownText;
        KindText = UnknownText;
        SizeText = UnknownText;
        LastWriteTimeText = UnknownText;
        ExtensionText = UnknownText;
        FilePathText = UnknownText;
        LocationText = UnknownText;
        FolderText = UnknownText;
    }

    private async Task LoadMetadataAsync(MediaItemViewModel item, bool keepCurrentText = false)
    {
        CancelMetadataLoad();

        var store = _owner.Store;

        if (store is null)
        {
            SetMetadataText(UnknownText);
            return;
        }

        var cancellation = CancellationTokenSource.CreateLinkedTokenSource(_owner.LibraryToken);
        _metadataCancellation = cancellation;
        IsMetadataLoading = true;

        if (!keepCurrentText)
        {
            SetMetadataText(LoadingText);
        }

        try
        {
            var metadata = await store.GetMetadataAsync(item.Id, cancellation.Token);

            if (metadata is null && !item.IsMissing && File.Exists(item.FilePath))
            {
                metadata = await _metadataService.ExtractAsync(
                    item.FilePath,
                    item.Kind,
                    cancellation.Token);

                if (metadata is not null)
                {
                    await store.SaveMetadataAsync(item.Id, metadata, cancellation.Token);
                }
            }

            if (cancellation.IsCancellationRequested || !ReferenceEquals(Primary, item))
            {
                return;
            }

            item.Metadata = metadata;
            ApplyMetadata(metadata);
            MetadataResolved?.Invoke(item.Id, metadata);
        }
        catch (OperationCanceledException)
        {
            // 元数据加载过程中选中项发生了变化。
        }
        catch (Exception)
        {
            if (!cancellation.IsCancellationRequested && ReferenceEquals(Primary, item))
            {
                ApplyMetadata(null);
            }
        }
        finally
        {
            if (ReferenceEquals(_metadataCancellation, cancellation))
            {
                _metadataCancellation = null;
                IsMetadataLoading = false;
            }

            cancellation.Dispose();
        }
    }

    private void CancelMetadataLoad()
    {
        if (_metadataCancellation is null)
        {
            return;
        }

        _metadataCancellation.Cancel();
        _metadataCancellation.Dispose();
        _metadataCancellation = null;
        IsMetadataLoading = false;
    }

    private void ApplyMetadata(MediaMetadata? metadata)
    {
        ResolutionText = FormatHelpers.FormatResolution(metadata?.Width, metadata?.Height);
        DurationText = metadata?.Duration is { } duration
            ? FormatHelpers.FormatDuration(duration)
            : UnknownText;
        VideoCodecText = string.IsNullOrWhiteSpace(metadata?.VideoCodec) ? UnknownText : metadata!.VideoCodec!;
        AudioCodecText = string.IsNullOrWhiteSpace(metadata?.AudioCodec) ? UnknownText : metadata!.AudioCodec!;
        BitrateText = FormatHelpers.FormatBitrate(metadata?.Bitrate);
        FrameRateText = FormatHelpers.FormatFrameRate(metadata?.FrameRate);
    }

    private void SetMetadataText(string text)
    {
        ResolutionText = text;
        DurationText = text;
        VideoCodecText = text;
        AudioCodecText = text;
        BitrateText = text;
        FrameRateText = text;
    }

    private void UpdateStars()
    {
        var rating = Primary?.Rating ?? 0;

        foreach (var star in Stars)
        {
            star.IsFilled = star.Value <= rating;
        }

        OnPropertyChanged(nameof(RatingSummary));
    }

    /// <summary>打开标签选择框，并把选中的标签添加到每一个选中项。</summary>
    [RelayCommand(CanExecute = nameof(CanAddTags))]
    private async Task AddTagsAsync()
    {
        var store = _owner.Store;

        if (store is null || _selected.Count == 0)
        {
            return;
        }

        var assigned = new HashSet<long>();
        var partiallyAssigned = new HashSet<long>();

        foreach (var tag in _libraryTags)
        {
            var withTag = _selected.Count(item => item.HasTag(tag.Id));

            if (withTag == _selected.Count)
            {
                assigned.Add(tag.Id);
            }
            else if (withTag > 0)
            {
                partiallyAssigned.Add(tag.Id);
            }
        }

        var picked = _owner.Dialogs.PickTagsToAdd(
            _libraryTags,
            _libraryTagGroups,
            assigned,
            partiallyAssigned,
            _selected.Count);

        if (picked is null || picked.Count == 0)
        {
            return;
        }

        var ids = _selected.Select(media => media.Id).ToList();

        try
        {
            foreach (var tag in picked)
            {
                await store.AddTagToMediaAsync(ids, tag.Id);
            }

            foreach (var media in _selected)
            {
                foreach (var tag in picked)
                {
                    media.AddTag(tag);
                }
            }

            RebuildAssignedTags();
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已为 {ids.Count} 项媒体添加 {picked.Count} 个标签。");
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"添加标签失败：{exception.Message}");
            RebuildAssignedTags();
        }
    }

    private bool CanAddTags() =>
        _owner.Store is not null && _selected.Count > 0 && _libraryTags.Count > 0;

    /// <summary>从每一个选中项中移除一个标签。</summary>
    [RelayCommand]
    private async Task RemoveTagAsync(TagAssignmentViewModel? assignment)
    {
        var store = _owner.Store;

        if (store is null || assignment is null || _selected.Count == 0)
        {
            return;
        }

        var ids = _selected.Select(media => media.Id).ToList();

        try
        {
            await store.RemoveTagFromMediaAsync(ids, assignment.Id);

            foreach (var media in _selected)
            {
                media.RemoveTag(assignment.Id);
            }

            RebuildAssignedTags();
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已从 {ids.Count} 项媒体移除标签“{assignment.Name}”。");
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"移除标签失败：{exception.Message}");
            RebuildAssignedTags();
        }
    }

    private void RebuildAssignedTags()
    {
        AssignedTags.Clear();

        if (_selected.Count > 0)
        {
            var chips = _libraryTags
                .Select(tag => (Tag: tag, Count: _selected.Count(item => item.HasTag(tag.Id))))
                .Where(entry => entry.Count > 0)
                .OrderBy(entry => entry.Tag.Name, StringComparer.CurrentCultureIgnoreCase)
                .Select(entry => new TagAssignmentViewModel(entry.Tag, entry.Count < _selected.Count));

            foreach (var chip in chips)
            {
                AssignedTags.Add(chip);
            }
        }

        NotifyTagPanelState();
    }

    private void NotifyTagPanelState()
    {
        OnPropertyChanged(nameof(HasAssignedTags));
        OnPropertyChanged(nameof(ShowNoAssignedTagsHint));
    }

    partial void OnPrimaryChanged(MediaItemViewModel? value) =>
        NotifyComputedProperties();

    partial void OnSelectionCountChanged(int value) =>
        NotifyComputedProperties();

    partial void OnRatingNoteChanged(string value)
    {
        OnPropertyChanged(nameof(HasRatingNote));
        OnPropertyChanged(nameof(RatingNoteToolTip));
    }
}
