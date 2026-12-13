using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 查找某个文件夹中长度非常接近、因而可能互为副本的视频。
/// </summary>
public interface IDuplicateScanService
{
    /// <summary>
    /// 按视频时长比较 <paramref name="scope"/> 中的视频，并返回疑似重复的分组。
    /// 尚未读取过的时长会先逐个文件测量，并存入资源库；所有失败都会在结果中报告而不会抛出异常，
    /// 因此即使某个文件夹中含有损坏的视频，那些能够读取的视频仍会得到分组结果。
    /// 候选视频的缩略图也会计算哈希（除非关闭 <see cref="DuplicateScanOptions.CompareThumbnails"/>），
    /// 这样除了长度之外还可以比较两个候选视频的画面。
    /// </summary>
    /// <param name="library">已打开的资源库，用于解析所存储的路径。</param>
    /// <param name="store">该资源库的存储。</param>
    /// <param name="scope">要比较的文件夹；子文件夹是否参与由 <see cref="MediaQuery.IncludeSubfolders"/> 决定。</param>
    /// <param name="options">比较所用的容差与范围选项。</param>
    /// <param name="progress">报告测量进度以及切换到分组阶段的时机。</param>
    /// <param name="cancellationToken">停止扫描；已测量的内容会保留在资源库中。</param>
    Task<DuplicateScanResult> ScanAsync(
        Library library,
        ILibraryStore store,
        MediaQuery scope,
        DuplicateScanOptions options,
        IProgress<DuplicateScanProgress>? progress = null,
        CancellationToken cancellationToken = default);
}
