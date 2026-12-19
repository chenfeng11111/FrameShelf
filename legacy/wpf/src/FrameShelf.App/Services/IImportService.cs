using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 将媒体文件导入资源库：可以复制到资源库文件夹内，也可以就地引用。
/// </summary>
public interface IImportService
{
    /// <summary>
    /// 列出在给定文件和文件夹中找到的受支持媒体文件，但不执行导入。
    /// 不支持的文件以及资源库数据目录中的所有内容都会被排除。
    /// </summary>
    Task<IReadOnlyList<MediaItem>> EnumerateCandidatesAsync(
        IEnumerable<string> sourcePaths,
        bool recursive = true,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 导入在 <see cref="ImportRequest.SourcePaths"/> 中找到的媒体文件。
    /// 资源库中已登记的项会被跳过。取消时，已导入的项会保留在资源库中。
    /// </summary>
    Task<ImportResult> ImportAsync(
        Library library,
        ILibraryStore store,
        ImportRequest request,
        IProgress<ImportProgress>? progress = null,
        CancellationToken cancellationToken = default);
}
