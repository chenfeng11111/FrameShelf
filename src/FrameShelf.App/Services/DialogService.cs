using System.IO;
using System.Windows;
using FrameShelf.App.Helpers;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;
using FrameShelf.App.Views;
using Microsoft.Win32;

namespace FrameShelf.App.Services;

/// <summary>
/// 创建视图模型所使用的 WPF 弹窗。消息框和文件选择框都托管在这里，
/// 因此没有任何视图模型需要引用窗口类型。
/// </summary>
public sealed class DialogService : IDialogService
{
    private readonly IAppSettingsService _settings;

    /// <summary>
    /// 创建该服务。可调整大小的弹窗会在应用设置中记住关闭时的尺寸，
    /// 以便再次打开时保持该尺寸 - 重启之后也是如此。
    /// </summary>
    public DialogService(IAppSettingsService settings)
    {
        _settings = settings ?? throw new ArgumentNullException(nameof(settings));
    }

    /// <inheritdoc />
    public string? PickFolder(string title, string? initialDirectory = null)
    {
        var dialog = new OpenFolderDialog
        {
            Title = title,
            Multiselect = false
        };

        if (!string.IsNullOrWhiteSpace(initialDirectory) && Directory.Exists(initialDirectory))
        {
            dialog.InitialDirectory = initialDirectory;
        }

        return dialog.ShowDialog() == true ? dialog.FolderName : null;
    }

    /// <inheritdoc />
    public IReadOnlyList<string>? PickMediaFiles(string title = "选择媒体文件")
    {
        var dialog = new OpenFileDialog
        {
            Title = title,
            Multiselect = true,
            CheckFileExists = true,
            Filter = MediaFormats.BuildOpenFileFilter()
        };

        return dialog.ShowDialog() == true ? dialog.FileNames : null;
    }

    /// <inheritdoc />
    public IReadOnlyList<string>? PickFolders(string title = "选择文件夹")
    {
        var dialog = new OpenFolderDialog
        {
            Title = title,
            Multiselect = true
        };

        return dialog.ShowDialog() == true ? dialog.FolderNames : null;
    }

    /// <inheritdoc />
    public bool Confirm(string message, string title = "FrameShelf") =>
        ShowMessage(message, title, MessageBoxButton.YesNo, MessageBoxImage.Warning) == MessageBoxResult.Yes;

    /// <inheritdoc />
    public void ShowError(string message, string title = "FrameShelf") =>
        _ = ShowMessage(message, title, MessageBoxButton.OK, MessageBoxImage.Error);

    /// <inheritdoc />
    public string? PromptText(string title, string label, string initialValue = "")
    {
        var dialog = new TextPromptDialog(title, label, initialValue)
        {
            Owner = MainWindow
        };

        return dialog.ShowDialog() == true ? dialog.Value : null;
    }

    /// <inheritdoc />
    public string? PromptRatingNote(string initialValue = "")
    {
        var dialog = new RatingNoteDialog(initialValue)
        {
            Owner = MainWindow
        };

        return dialog.ShowDialog() == true ? dialog.Value : null;
    }

    /// <inheritdoc />
    public NewLibraryRequest? CreateLibrary(string? initialFolder = null)
    {
        var viewModel = new NewLibraryDialogViewModel(this, initialFolder);
        var dialog = new NewLibraryDialog
        {
            DataContext = viewModel,
            Owner = MainWindow
        };

        return dialog.ShowDialog() == true ? viewModel.Result : null;
    }

    /// <inheritdoc />
    public bool ShowImportDialog(ImportDialogViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);

        var dialog = new ImportDialog
        {
            DataContext = viewModel,
            Owner = MainWindow
        };

        DialogSizeMemory.Attach(dialog, _settings, DialogSizeKeys.ImportMedia);

        void OnCloseRequested() => dialog.DialogResult = true;

        viewModel.CloseRequested += OnCloseRequested;

        try
        {
            return dialog.ShowDialog() == true;
        }
        finally
        {
            viewModel.CloseRequested -= OnCloseRequested;
        }
    }

    /// <inheritdoc />
    public MoveToRequest? PickLibraryFolder(string title, IReadOnlyList<string> folders, string? initialFolder)
    {
        ArgumentNullException.ThrowIfNull(folders);

        var viewModel = new MoveToDialogViewModel(folders, initialFolder);
        var dialog = new MoveToDialog
        {
            DataContext = viewModel,
            Owner = MainWindow,
            Title = title
        };

        DialogSizeMemory.Attach(dialog, _settings, DialogSizeKeys.MoveTo);

        return dialog.ShowDialog() == true ? viewModel.Result : null;
    }

    /// <inheritdoc />
    public DuplicateDialogResult? ShowDuplicateVideosDialog(DuplicateVideosDialogViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);

        var dialog = new DuplicateVideosDialog
        {
            DataContext = viewModel,
            Owner = MainWindow
        };

        dialog.PreviewColumnRatio = _settings.Current.DuplicatePreviewRatio;

        DialogSizeMemory.Attach(dialog, _settings, DialogSizeKeys.DuplicateVideos);

        void OnCloseRequested() => dialog.DialogResult = true;

        viewModel.CloseRequested += OnCloseRequested;

        try
        {
            var confirmed = dialog.ShowDialog() == true;

            RememberDuplicateSplit(dialog);

            return confirmed ? viewModel.Result : null;
        }
        finally
        {
            viewModel.CloseRequested -= OnCloseRequested;
        }
    }

    /// <summary>
    /// 在重复项窗口关闭后保存其分隔条位置。占比取自星号权重，
    /// 用户拖动分隔条时由分隔条重写这些权重，因此当窗口过窄、
    /// 达不到最小列宽时该占比也不会变化。
    /// </summary>
    private void RememberDuplicateSplit(DuplicateVideosDialog dialog)
    {
        _settings.Current.DuplicatePreviewRatio = dialog.PreviewColumnRatio;

        try
        {
            _settings.Save();
        }
        catch (Exception)
        {
            // 偏好设置只是尽力保存；此时弹窗已经关闭。
        }
    }

    /// <inheritdoc />
    public IReadOnlyList<Tag>? PickTagsToAdd(
        IReadOnlyList<Tag> libraryTags,
        IReadOnlyList<TagGroup> tagGroups,
        IReadOnlyCollection<long> assignedTagIds,
        IReadOnlyCollection<long> partiallyAssignedTagIds,
        int mediaCount)
    {
        ArgumentNullException.ThrowIfNull(libraryTags);
        ArgumentNullException.ThrowIfNull(tagGroups);
        ArgumentNullException.ThrowIfNull(assignedTagIds);
        ArgumentNullException.ThrowIfNull(partiallyAssignedTagIds);

        var viewModel = new TagPickerDialogViewModel(
            libraryTags,
            tagGroups,
            assignedTagIds,
            partiallyAssignedTagIds,
            mediaCount);

        var dialog = new TagPickerDialog
        {
            DataContext = viewModel,
            Owner = MainWindow
        };

        DialogSizeMemory.Attach(dialog, _settings, DialogSizeKeys.TagPicker);

        return dialog.ShowDialog() == true ? viewModel.Result : null;
    }

    private static Window? MainWindow => Application.Current?.MainWindow;

    private static MessageBoxResult ShowMessage(
        string message,
        string title,
        MessageBoxButton buttons,
        MessageBoxImage image)
    {
        var owner = MainWindow;

        return owner is null
            ? MessageBox.Show(message, title, buttons, image)
            : MessageBox.Show(owner, message, title, buttons, image);
    }
}
