using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Reads technical metadata from media files.
/// </summary>
public interface IMetadataService
{
    /// <summary>Reads the metadata of a file. Returns null when it cannot be read.</summary>
    Task<MediaMetadata?> ExtractAsync(
        string filePath,
        MediaKind kind,
        CancellationToken cancellationToken = default);
}
