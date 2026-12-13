using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 占位缩略图服务，在实现真正的缓存与生成器之前使用。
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
