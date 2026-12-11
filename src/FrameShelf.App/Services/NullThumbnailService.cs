using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Placeholder thumbnail service used until the real cache and generator are implemented.
/// </summary>
public sealed class NullThumbnailService : IThumbnailService
{
    /// <inheritdoc />
    public Task<string?> GetThumbnailAsync(
        Library library,
        MediaRecord record,
        CancellationToken cancellationToken = default) =>
        Task.FromResult<string?>(null);

    /// <inheritdoc />
    public Task EnsureCacheWithinLimitAsync(
        Library library,
        CancellationToken cancellationToken = default) =>
        Task.CompletedTask;
}
