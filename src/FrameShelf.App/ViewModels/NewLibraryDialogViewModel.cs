using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>State of the new-library dialog: target folder and library name.</summary>
public partial class NewLibraryDialogViewModel : ObservableObject
{
    private readonly IDialogService _dialogs;
    private string _lastSuggestedName = string.Empty;

    /// <summary>Creates the dialog state, optionally pre-filled with a folder.</summary>
    public NewLibraryDialogViewModel(IDialogService dialogs, string? initialFolder)
    {
        _dialogs = dialogs ?? throw new ArgumentNullException(nameof(dialogs));

        if (!string.IsNullOrWhiteSpace(initialFolder))
        {
            FolderPath = initialFolder;
            Name = SuggestName(initialFolder);
            _lastSuggestedName = Name;
        }
    }

    [ObservableProperty]
    private string _folderPath = string.Empty;

    [ObservableProperty]
    private string _name = string.Empty;

    [ObservableProperty]
    private string? _errorText;

    /// <summary>Set when the user accepts the dialog.</summary>
    public NewLibraryRequest? Result { get; private set; }

    [RelayCommand]
    private void BrowseFolder()
    {
        var folder = _dialogs.PickFolder("选择资源库文件夹", FolderPath);

        if (folder is null)
        {
            return;
        }

        FolderPath = folder;

        if (string.IsNullOrWhiteSpace(Name)
            || string.Equals(Name, _lastSuggestedName, StringComparison.Ordinal))
        {
            Name = SuggestName(folder);
            _lastSuggestedName = Name;
        }
    }

    /// <summary>Validates the inputs and prepares the result. Returns false and sets an error otherwise.</summary>
    public bool TryAccept()
    {
        var folder = FolderPath.Trim();

        if (folder.Length == 0)
        {
            ErrorText = "请选择资源库文件夹。";
            return false;
        }

        if (!Directory.Exists(folder))
        {
            ErrorText = "所选文件夹不存在。";
            return false;
        }

        var name = Name.Trim();

        if (name.Length == 0)
        {
            name = SuggestName(folder);
        }

        ErrorText = null;
        Result = new NewLibraryRequest(folder, name);
        return true;
    }

    private static string SuggestName(string folder)
    {
        var trimmed = folder.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
        var name = Path.GetFileName(trimmed);

        return string.IsNullOrWhiteSpace(name) ? trimmed : name;
    }
}
