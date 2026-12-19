using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 从媒体文件中读取技术元数据。
/// </summary>
public interface IMetadataService
{
    /// <summary>读取文件的元数据。无法读取时返回 null。</summary>
    Task<MediaMetadata?> ExtractAsync(
        string filePath,
        MediaKind kind,
        CancellationToken cancellationToken = default);
}
