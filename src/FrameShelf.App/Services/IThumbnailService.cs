using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 为媒体项提供缩略图。缩略图缓存在资源库内部。
/// </summary>
public interface IThumbnailService
{
    /// <summary>
    /// 返回该记录的缩略图路径，需要时在资源库中生成并缓存缩略图。
    /// 无法生成缩略图时返回 null。
    /// </summary>
    Task<string?> GetThumbnailAsync(
        Library library,
        MediaRecord record,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 当资源库的缓存超过配置的上限时，删除最近最少使用的缓存缩略图。
    /// 打开资源库时也会调用它，这样之前会话遗留的缓存
    /// 同样会被限制在上限之内。
    /// </summary>
    Task EnsureCacheWithinLimitAsync(
        Library library,
        CancellationToken cancellationToken = default);
}
