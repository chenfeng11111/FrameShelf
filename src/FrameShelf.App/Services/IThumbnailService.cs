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

    /// <summary>
    /// Deletes the least recently used cached thumbnails when the cache of the library is larger than
    /// the configured limit. Called when a library is opened so that a cache left over from earlier
    /// sessions is bounded as well.
    /// </summary>
    Task EnsureCacheWithinLimitAsync(
        Library library,
        CancellationToken cancellationToken = default);
}
