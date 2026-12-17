using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 读取单个视频的技术元数据并保存下来，从而得知它的时长。
/// </summary>
/// <remarks>
/// <para>
/// 浏览区的后台时长索引和查重都会在用户等待时读取时长，而且二者都必须对资源库数据库
/// 遵守同样的约定：
/// </para>
/// <list type="bullet">
/// <item><description>
/// 已经读取、但没有得到任何可用信息的文件会保存一条空的元数据行，因为该行就是这次尝试的
/// 记录，可以避免同一个损坏的文件被反复打开；
/// </description></item>
/// <item><description>
/// 暂时缺失的文件则完全不写入，等它回来之后会再分析一次。
/// </description></item>
/// </list>
/// </remarks>
internal static class VideoDurationReader
{
    /// <summary>分析一个视频并保存结果。找到时长时返回 true。</summary>
    public static async Task<bool> EnsureMetadataAsync(
        MediaRecord record,
        Library library,
        ILibraryStore store,
        IMetadataService metadata,
        CancellationToken cancellationToken,
        MediaPlaybackCoordinator? playbackCoordinator = null)
    {
        ArgumentNullException.ThrowIfNull(record);
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(metadata);

        var path = record.ResolvePath(library.RootPath);

        if (playbackCoordinator is not null)
        {
            // 该文件正在预览播放时，延后读取元数据，避免与播放争抢磁盘。
            await playbackCoordinator
                .WaitWhilePlayingAsync(path, cancellationToken)
                .ConfigureAwait(false);
        }

        if (!File.Exists(path))
        {
            return false;
        }

        MediaMetadata? result;

        try
        {
            result = await metadata
                .ExtractAsync(path, MediaKind.Video, cancellationToken)
                .ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            result = null;
        }

        await store
            .SaveMetadataAsync(
                record.Id,
                result ?? new MediaMetadata { ExtractedAt = DateTimeOffset.UtcNow },
                cancellationToken)
            .ConfigureAwait(false);

        return result?.Duration is { } duration && duration > TimeSpan.Zero;
    }
}
