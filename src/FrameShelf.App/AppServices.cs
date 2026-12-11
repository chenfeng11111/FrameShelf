namespace FrameShelf.App;

/// <summary>
/// Application composition root. Long-lived services (LibVLC, SQLite, thumbnail cache, ...)
/// will be created and disposed here as the project grows.
/// </summary>
public sealed class AppServices : IDisposable
{
    public Services.IFolderScanner FolderScanner { get; } = new Services.FolderScanner();

    public void Dispose()
    {
        // Nothing to dispose yet.
    }
}
