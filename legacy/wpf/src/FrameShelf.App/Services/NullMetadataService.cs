using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 占位元数据服务，在实现媒体分析之前使用。
/// </summary>
public sealed class NullMetadataService : IMetadataService
{
    /// <inheritdoc />
    public Task<MediaMetadata?> ExtractAsync(
        string filePath,
        MediaKind kind,
        CancellationToken cancellationToken = default) =>
        Task.FromResult<MediaMetadata?>(null);
}
