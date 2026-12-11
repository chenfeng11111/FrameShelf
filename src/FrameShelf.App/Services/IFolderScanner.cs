using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

public interface IFolderScanner
{
    Task<IReadOnlyList<MediaItem>> ScanAsync(
        string folderPath,
        CancellationToken cancellationToken = default);
}
