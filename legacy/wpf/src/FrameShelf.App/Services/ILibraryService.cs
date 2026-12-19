using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 创建并打开资源库。
/// </summary>
public interface ILibraryService
{
    /// <summary>当文件夹中包含资源库清单时返回 true。</summary>
    bool IsLibrary(string folderPath);

    /// <summary>
    /// 在给定文件夹中创建资源库：隐藏的数据目录、清单和已初始化的数据库。
    /// 当该文件夹已经是资源库时抛出 <see cref="InvalidOperationException"/>。
    /// </summary>
    Task<Library> CreateAsync(string rootPath, string name, CancellationToken cancellationToken = default);

    /// <summary>
    /// 打开给定文件夹中的资源库，并校验其格式版本。
    /// 当该处不存在资源库时抛出 <see cref="DirectoryNotFoundException"/>。
    /// </summary>
    Task<Library> OpenAsync(string rootPath, CancellationToken cancellationToken = default);

    /// <summary>打开资源库数据库，并应用待执行的迁移。</summary>
    Task<ILibraryStore> OpenStoreAsync(Library library, CancellationToken cancellationToken = default);
}
