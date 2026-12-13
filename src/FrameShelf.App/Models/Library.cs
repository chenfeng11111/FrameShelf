using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// 一个已打开的资源库：存放媒体集合及其全部数据的文件夹。
/// </summary>
public sealed class Library
{
    public const string DataDirectoryName = ".frameshelf";
    public const string ManifestFileName = "library.json";
    public const string DatabaseFileName = "library.db";
    public const string ThumbnailDirectoryName = "thumbnails";

    /// <summary>本版本写入的格式版本；由更新版本创建的资源库会被拒绝。</summary>
    public const int CurrentFormatVersion = 1;

    public Library(string rootPath, string name)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(rootPath);

        RootPath = Path.TrimEndingDirectorySeparator(Path.GetFullPath(rootPath));
        Name = name;
    }

    /// <summary>资源库文件夹的绝对路径。</summary>
    public string RootPath { get; }

    public string Name { get; }

    /// <summary>存放全部资源库数据的隐藏目录。</summary>
    public string DataDirectory => Path.Combine(RootPath, DataDirectoryName);

    public string ManifestPath => Path.Combine(DataDirectory, ManifestFileName);

    public string DatabasePath => Path.Combine(DataDirectory, DatabaseFileName);

    public string ThumbnailDirectory => Path.Combine(DataDirectory, ThumbnailDirectoryName);

    public string ResolvePath(MediaRecord record) => record.ResolvePath(RootPath);

    /// <summary>
    /// 当路径位于资源库文件夹内、且不在数据目录中时返回 true。
    /// </summary>
    public bool ContainsFile(string fullPath) =>
        TryGetRelativePath(fullPath, out var relative)
        && relative != "."
        && !IsDataPath(relative);

    /// <summary>
    /// 当路径为资源库文件夹本身或其内部的某个文件夹（不含数据目录）时返回 true。
    /// </summary>
    public bool ContainsFolder(string fullPath) =>
        TryGetRelativePath(fullPath, out var relative)
        && !IsDataPath(relative);

    /// <summary>
    /// 获取资源库文件夹内某个文件相对资源库的路径
    /// （例如 <c>旅行\2024\a.jpg</c>）。路径在资源库之外时返回 false。
    /// </summary>
    public bool TryGetRelativePath(string fullPath, out string relativePath)
    {
        relativePath = Path.GetRelativePath(RootPath, Path.GetFullPath(fullPath));

        if (Path.IsPathRooted(relativePath)
            || relativePath == ".."
            || relativePath.StartsWith(".." + Path.DirectorySeparatorChar, StringComparison.Ordinal))
        {
            relativePath = string.Empty;
            return false;
        }

        return true;
    }

    private static bool IsDataPath(string relativePath) =>
        relativePath.Equals(DataDirectoryName, StringComparison.OrdinalIgnoreCase)
        || relativePath.StartsWith(DataDirectoryName + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase);
}
