using FrameShelf.App.Services;

namespace FrameShelf.App;

/// <summary>
/// 应用程序的组装根。长生命周期的服务在这里创建和释放。
/// </summary>
public sealed class AppServices : IDisposable
{
    public AppServices()
    {
        ImportService = new ImportService(FolderScanner);
        ThumbnailService = new ThumbnailService(Settings);
        DuplicateScanService = new DuplicateScanService(MetadataService, ThumbnailService);
        Settings.Load();
        Dialogs = new DialogService(Settings);
    }

    public IFolderScanner FolderScanner { get; } = new FolderScanner();

    public ILibraryService LibraryService { get; } = new LibraryService();

    public IImportService ImportService { get; }

    public ILibraryOrganizer LibraryOrganizer { get; } = new LibraryOrganizer();

    public IAppSettingsService Settings { get; } = new AppSettingsService();

    public IThumbnailService ThumbnailService { get; }

    public IMetadataService MetadataService { get; } = new MediaInfoMetadataService();

    /// <summary>为查重窗口按时长比较同一文件夹内的视频。</summary>
    public IDuplicateScanService DuplicateScanService { get; }

    public IDialogService Dialogs { get; }

    public void Dispose()
    {
        // 上面的每个服务都是无状态的，或者每次调用时才打开连接，因此暂时没有需要释放的资源。
    }
}
