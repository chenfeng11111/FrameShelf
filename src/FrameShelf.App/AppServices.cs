using FrameShelf.App.Services;

namespace FrameShelf.App;

/// <summary>
/// Application composition root. Long-lived services are created and disposed here.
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

    /// <summary>Compares the videos of one folder by duration for the duplicate window.</summary>
    public IDuplicateScanService DuplicateScanService { get; }

    public IDialogService Dialogs { get; }

    public void Dispose()
    {
        // Every service above is stateless or opens connections per call, so there is nothing to release yet.
    }
}
