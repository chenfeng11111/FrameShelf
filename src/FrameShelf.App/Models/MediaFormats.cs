using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// Supported image and video extensions, shared by the scanner, the importer and the file dialogs.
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
    /// Image formats that can contain more than one frame. The preview plays them frame by frame
    /// instead of showing only the first frame.
    /// </summary>
    public static IReadOnlySet<string> AnimatedImageExtensions { get; } = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
    {
        ".gif", ".webp", ".png", ".avif"
    };

    /// <summary>Returns the media kind for a path, or null when the extension is not supported.</summary>
    public static MediaKind? GetKind(string filePath)
    {
        var extension = Path.GetExtension(filePath);

        if (ImageExtensions.Contains(extension))
        {
            return MediaKind.Image;
        }

        return VideoExtensions.Contains(extension) ? MediaKind.Video : null;
    }

    /// <summary>Returns true when the file is an image format that may contain animation.</summary>
    public static bool SupportsAnimation(string filePath) =>
        AnimatedImageExtensions.Contains(Path.GetExtension(filePath));

    /// <summary>Builds the filter string for <c>Microsoft.Win32.OpenFileDialog</c>.</summary>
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
