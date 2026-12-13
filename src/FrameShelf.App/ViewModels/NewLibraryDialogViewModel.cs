using System.IO;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Services;

namespace FrameShelf.App.ViewModels;

/// <summary>新建资源库弹窗的状态：目标文件夹与资源库名称。</summary>
public partial class NewLibraryDialogViewModel : ObservableObject
{
    private readonly IDialogService _dialogs;
    private string _lastSuggestedName = string.Empty;

    /// <summary>创建弹窗状态，可选择用某个文件夹预填充。</summary>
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

    /// <summary>用户确认弹窗时设置。</summary>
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

    /// <summary>校验输入并准备结果。校验失败时返回 false 并设置错误信息。</summary>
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
