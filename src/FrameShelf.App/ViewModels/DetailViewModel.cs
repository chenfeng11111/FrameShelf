using System.Collections.ObjectModel;
using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The right-bottom panel: file information, metadata, rating and the tags of the selected media
/// items. Rating and tag changes apply to every selected item; tags are added through a picker
/// dialog and removed from the chip list.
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

    /// <summary>Creates the detail panel.</summary>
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

    /// <summary>Tags of the current selection, shown as chips that can be removed one by one.</summary>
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
    /// True when the folder tree can show the folder of the selection. Files stored directly in the
    /// library root have no node of their own, so there is nowhere to jump to.
    /// </summary>
    public bool CanRevealInFolder => Primary is { } primary && RevealRules.CanReveal(primary.Record);

    /// <summary>True when the primary selection is a video; controls the video-only metadata rows.</summary>
    public bool IsVideo => Primary?.Kind == MediaKind.Video;

    /// <summary>Title of the metadata column: "视频信息" or "图片信息".</summary>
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

    /// <summary>The application's single rating note, shown in the note button's tooltip.</summary>
    [ObservableProperty]
    private string _ratingNote = string.Empty;

    public bool HasRatingNote => RatingNote.Length > 0;

    /// <summary>What the note button shows on hover: the note, or a hint when there is none.</summary>
    public string RatingNoteToolTip => HasRatingNote
        ? RatingNote
        : "暂无评分备注，点击添加";

    public bool HasTags => _libraryTags.Count > 0;

    public bool ShowTagHint => _libraryTags.Count == 0;

    /// <summary>True when the current selection carries at least one tag.</summary>
    public bool HasAssignedTags => AssignedTags.Count > 0;

    /// <summary>True when tags exist but none of them is attached to the selection yet.</summary>
    public bool ShowNoAssignedTagsHint => HasSelection && HasTags && AssignedTags.Count == 0;

    /// <summary>Replaces the selection shown by the detail panel.</summary>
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

            // The browser re-sorts in the background while durations are being read; the panel must
            // not fall back to "读取中…" every time the same media is handed over again.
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
    /// Replaces the library's tag dictionary (and the groups that organize it) used when adding tags
    /// to the selection.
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

    /// <summary>Clears the panel when the library closes.</summary>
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
    /// Switches the browser and the folder tree to the folder of the selected media, so that the
    /// siblings of a file found in "全部媒体" or in a search result can be browsed. The current
    /// filters (search, rating, tags) are kept: the item stays visible, and the toolbar's "清除筛选"
    /// returns to the whole library.
    /// </summary>
    [RelayCommand(CanExecute = nameof(CanRevealInFolder))]
    private async Task RevealInFolderAsync()
    {
        if (Primary?.Record is not { } record)
        {
            return;
        }

        // A move or a removal in flight is already rewriting the library; reloading the browser
        // underneath it would show a half-moved state and fight over the folder the tree selects.
        if (_owner.IsBusy)
        {
            _owner.SetStatus("上一个操作还在进行，请稍后再定位到文件夹。");
            return;
        }

        await _owner.RevealInBrowserAsync(record);
    }

    /// <summary>Sets the rating of every selected item; clicking the current value clears it.</summary>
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
    /// Opens the note dialog and stores the edited note in the application settings. The note is
    /// global: it is not attached to the selection or to the open library.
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
        }
        catch (OperationCanceledException)
        {
            // The selection changed while the metadata was loading.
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

    /// <summary>Opens the tag picker and adds the chosen tags to every selected item.</summary>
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

    /// <summary>Removes a tag from every selected item.</summary>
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
