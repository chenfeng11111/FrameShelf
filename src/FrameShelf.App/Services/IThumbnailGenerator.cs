using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 缩略图生成管线中单个步骤的输入。
/// </summary>
/// <param name="SourcePath">生成缩略图所用媒体文件的绝对路径。</param>
/// <param name="DestinationPath">生成器需要写入的文件的绝对路径。</param>
/// <param name="Kind">媒体文件的类型。</param>
/// <param name="FfmpegPath">配置的 ffmpeg 可执行文件；若应从 PATH 中查找 ffmpeg，则为 null。</param>
internal sealed record ThumbnailRequest(
    string SourcePath,
    string DestinationPath,
    MediaKind Kind,
    string? FfmpegPath);

/// <summary>
/// 缩略图生成管线中的一个步骤。生成器把一个 JPEG 文件写入目标路径，
/// 并报告是否成功；由服务决定接下来运行哪个生成器。
/// </summary>
internal interface IThumbnailGenerator
{
    /// <summary>
    /// 为 <see cref="ThumbnailRequest.SourcePath"/> 创建缩略图，并写入
    /// <see cref="ThumbnailRequest.DestinationPath"/>。无法生成缩略图时返回 false。
    /// </summary>
    Task<bool> TryGenerateAsync(ThumbnailRequest request, CancellationToken cancellationToken);
}
