using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Services;

/// <summary>Values collected by the new-library dialog.</summary>
public sealed record NewLibraryRequest(string FolderPath, string Name);

/// <summary>Target folder chosen in the move dialog; a null folder means the library root.</summary>
public sealed record MoveToRequest(string? TargetFolder);

/// <summary>
/// What the duplicate window asks the main window to do once it closes: remove the checked copies
/// (they go to the Recycle Bin after the user confirms), or show one video in the browser.
/// </summary>
public sealed record DuplicateDialogResult(IReadOnlyList<MediaRecord> Remove, MediaRecord? Reveal);

/// <summary>
/// Window and dialog interaction used by view models. Implementations create WPF dialogs so that
/// view models never reference a window type directly.
/// </summary>
public interface IDialogService
{
    /// <summary>Shows a folder picker and returns the selected folder, or null when cancelled.</summary>
    string? PickFolder(string title, string? initialDirectory = null);

    /// <summary>Shows a multi-select media file picker and returns the selected files.</summary>
    IReadOnlyList<string>? PickMediaFiles(string title = "选择媒体文件");

    /// <summary>Shows a multi-select folder picker and returns the selected folders.</summary>
    IReadOnlyList<string>? PickFolders(string title = "选择文件夹");

    /// <summary>Asks the user to confirm an action.</summary>
    bool Confirm(string message, string title = "FrameShelf");

    /// <summary>Shows an error message.</summary>
    void ShowError(string message, string title = "FrameShelf");

    /// <summary>Asks for a single line of text; returns null when cancelled.</summary>
    string? PromptText(string title, string label, string initialValue = "");

    /// <summary>Asks for the application's one rating note; returns null when cancelled.</summary>
    string? PromptRatingNote(string initialValue = "");

    /// <summary>Shows the dialog used to create a library; returns null when cancelled.</summary>
    NewLibraryRequest? CreateLibrary(string? initialFolder = null);

    /// <summary>Shows the import dialog modally. Returns true when the user closed it after starting an import.</summary>
    bool ShowImportDialog(ImportDialogViewModel viewModel);

    /// <summary>
    /// Shows the duplicate window modally. Returns what the user asked for — the checked copies to
    /// remove or one video to reveal — or null when the window was closed without an action.
    /// </summary>
    DuplicateDialogResult? ShowDuplicateVideosDialog(DuplicateVideosDialogViewModel viewModel);

    /// <summary>
    /// Shows the folder chooser of a library. <paramref name="folders"/> are library-relative paths;
    /// <paramref name="initialFolder"/> is preselected when it exists. Returns null when cancelled.
    /// </summary>
    MoveToRequest? PickLibraryFolder(string title, IReadOnlyList<string> folders, string? initialFolder);

    /// <summary>
    /// Shows the "add tags" picker for the selected media. <paramref name="libraryTags"/> is the tag
    /// dictionary and <paramref name="tagGroups"/> its groups (used only to organize the list);
    /// <paramref name="assignedTagIds"/> are the tags every selected item already carries,
    /// <paramref name="partiallyAssignedTagIds"/> the tags carried by only some of them, and
    /// <paramref name="mediaCount"/> the number of selected items. Returns the tags to add, or null
    /// when the dialog is cancelled.
    /// </summary>
    IReadOnlyList<Tag>? PickTagsToAdd(
        IReadOnlyList<Tag> libraryTags,
        IReadOnlyList<TagGroup> tagGroups,
        IReadOnlyCollection<long> assignedTagIds,
        IReadOnlyCollection<long> partiallyAssignedTagIds,
        int mediaCount);
}
