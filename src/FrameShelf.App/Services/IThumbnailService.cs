using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Provides thumbnails for media items. Thumbnails are cached inside the library.
/// </summary>
public interface IThumbnailService
{
    /// <summary>
    /// Returns the path of a thumbnail image for the record, generating and caching it in the library when needed.
    /// Returns null when no thumbnail can be produced.
    /// </summary>
    Task<string?> GetThumbnailAsync(
        Library library,
        MediaRecord record,
        CancellationToken cancellationToken = default);
}
