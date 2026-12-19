using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 决定来自应用外部的拖放操作中哪些路径可以由浏览区导入。路径是文件夹时可用，导入扫描器会
/// 在其中查找媒体；路径是文件时，其扩展名必须是受支持的图片或视频格式。
/// </summary>
public static class BrowseDropRules
{
    /// <summary>返回可以导入的路径，按拖放顺序排列且不含重复项。</summary>
    public static IReadOnlyList<string> AcceptedPaths(IEnumerable<string?>? droppedPaths)
    {
        if (droppedPaths is null)
        {
            return [];
        }

        var accepted = new List<string>();

        // Explorer 常把同一个文件两次放进拖放负载中，而把一个文件夹连同它里面的某个文件一起
        // 拖入时，那个文件也会被重复导入。导入器同样会去掉重复项，但拖放提示会把它们算进去。
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        foreach (var droppedPath in droppedPaths)
        {
            var path = droppedPath?.Trim();

            if (string.IsNullOrEmpty(path) || !seen.Add(path))
            {
                continue;
            }

            if (IsImportable(path))
            {
                accepted.Add(path);
            }
        }

        return accepted;
    }

    private static bool IsImportable(string path)
    {
        try
        {
            // 任何文件夹都按原样接受：导入器会遍历它，并在其中没有任何受支持文件时给出提示，
            // 这比静默拒绝该拖放要好。
            return Directory.Exists(path)
                || (File.Exists(path) && MediaFormats.GetKind(path) is not null);
        }
        catch (Exception exception) when (exception is ArgumentException
            or IOException
            or NotSupportedException
            or UnauthorizedAccessException
            or System.Security.SecurityException)
        {
            // 畸形的拖放负载不能破坏拖放操作。
            return false;
        }
    }
}
