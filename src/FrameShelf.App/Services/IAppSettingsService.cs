using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 存储在任意资源库之外的应用级偏好设置。
/// </summary>
public interface IAppSettingsService
{
    AppSettings Current { get; }

    /// <summary>从磁盘加载设置；文件缺失或无法读取时回退为默认值。</summary>
    void Load();

    void Save();

    /// <summary>把该资源库移到最近列表的顶部，最多保留十条。</summary>
    void AddRecentLibrary(Library library);

    void RemoveRecentLibrary(string rootPath);
}
