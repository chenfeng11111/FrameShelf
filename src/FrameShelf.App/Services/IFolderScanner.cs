using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

public interface IFolderScanner
{
    /// <summary>
    /// 枚举文件夹中受支持的图片和视频文件，用于收集导入候选。
    /// 不会进入资源库数据目录。
    /// </summary>
    Task<IReadOnlyList<MediaItem>> ScanAsync(
        string folderPath,
        bool recursive = true,
        CancellationToken cancellationToken = default);
}
