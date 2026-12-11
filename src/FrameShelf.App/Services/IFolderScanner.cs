using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

public interface IFolderScanner
{
    /// <summary>
    /// Enumerates supported image and video files in a folder. Used to collect import candidates.
    /// The library data directory is never entered.
    /// </summary>
    Task<IReadOnlyList<MediaItem>> ScanAsync(
        string folderPath,
        bool recursive = true,
        CancellationToken cancellationToken = default);
}
