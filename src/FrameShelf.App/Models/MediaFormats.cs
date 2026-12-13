using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// 受支持的图片与视频扩展名，由扫描器、导入器和文件对话框共用。
/// </summary>
public static class MediaFormats
{
    public static IReadOnlySet<string> ImageExtensions { get; } = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
    {
        ".jpg", ".jpeg", ".jfif", ".png", ".gif", ".bmp", ".webp",
        ".tif", ".tiff", ".avif", ".heic", ".heif"
    };

    public static IReadOnlySet<string> VideoExtensions { get; } = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
    {
        ".mp4", ".m4v", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm",
        ".mpg", ".mpeg", ".ts", ".m2ts", ".3gp", ".ogv"
    };

    /// <summary>
    /// 可以包含多帧的图片格式。预览会逐帧播放，而不是只显示第一帧。
    /// </summary>
    public static IReadOnlySet<string> AnimatedImageExtensions { get; } = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
    {
        ".gif", ".webp", ".png", ".avif"
    };

    /// <summary>返回路径对应的媒体类型；扩展名不受支持时返回 null。</summary>
    public static MediaKind? GetKind(string filePath)
    {
        var extension = Path.GetExtension(filePath);

        if (ImageExtensions.Contains(extension))
        {
            return MediaKind.Image;
        }

        return VideoExtensions.Contains(extension) ? MediaKind.Video : null;
    }

    /// <summary>当文件为可能包含动画的图片格式时返回 true。</summary>
    public static bool SupportsAnimation(string filePath) =>
        AnimatedImageExtensions.Contains(Path.GetExtension(filePath));

    /// <summary>为 <c>Microsoft.Win32.OpenFileDialog</c> 构建筛选字符串。</summary>
    public static string BuildOpenFileFilter()
    {
        static string Join(IEnumerable<string> extensions) =>
            string.Join(";", extensions.Select(extension => "*" + extension));

        return string.Join(
            "|",
            $"媒体文件|{Join(ImageExtensions.Concat(VideoExtensions))}",
            $"图片|{Join(ImageExtensions)}",
            $"视频|{Join(VideoExtensions)}",
            "所有文件|*.*");
    }
}
