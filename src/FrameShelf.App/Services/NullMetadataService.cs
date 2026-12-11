using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Placeholder metadata service used until media analysis is implemented.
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
