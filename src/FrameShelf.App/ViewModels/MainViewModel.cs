using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using Microsoft.Win32;

namespace FrameShelf.App.ViewModels;

public partial class MainViewModel : ObservableObject
{
    private readonly IFolderScanner _folderScanner;

    public MainViewModel(IFolderScanner folderScanner)
    {
        _folderScanner = folderScanner;
    }

    public ObservableCollection<MediaItem> Items { get; } = [];

    [ObservableProperty]
    private string? _folderPath;

    [ObservableProperty]
    private MediaItem? _selectedItem;

    [ObservableProperty]
    private bool _isBusy;

    [ObservableProperty]
    private string _statusText = "选择一个文件夹开始浏览。";

    [RelayCommand]
    private async Task OpenFolderAsync()
    {
        var dialog = new OpenFolderDialog
        {
            Title = "选择包含图片或视频的文件夹",
            Multiselect = false
        };

        if (dialog.ShowDialog() != true)
        {
            return;
        }

        FolderPath = dialog.FolderName;
        await LoadFolderAsync();
    }

    private async Task LoadFolderAsync()
    {
        if (string.IsNullOrWhiteSpace(FolderPath))
        {
            return;
        }

        try
        {
            IsBusy = true;
            StatusText = "正在扫描文件夹…";
            Items.Clear();
            SelectedItem = null;

            var items = await _folderScanner.ScanAsync(FolderPath);

            foreach (var item in items)
            {
                Items.Add(item);
            }

            StatusText = $"共 {Items.Count} 个媒体文件 · {FolderPath}";
        }
        catch (Exception ex)
        {
            StatusText = $"扫描失败：{ex.Message}";
        }
        finally
        {
            IsBusy = false;
        }
    }
}
