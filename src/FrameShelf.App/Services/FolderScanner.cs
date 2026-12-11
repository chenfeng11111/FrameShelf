using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Enumerates supported image and video files in a folder (non-recursive by design).
/// </summary>
public sealed class FolderScanner : IFolderScanner
{
    private static readonly HashSet<string> ImageExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".jpg", ".jpeg", ".jfif", ".png", ".gif", ".bmp", ".webp",
        ".tif", ".tiff", ".avif", ".heic", ".heif"
    };

    private static readonly HashSet<string> VideoExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".mp4", ".m4v", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm",
        ".mpg", ".mpeg", ".ts", ".m2ts", ".3gp", ".ogv"
    };

    public Task<IReadOnlyList<MediaItem>> ScanAsync(
        string folderPath,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(folderPath);

        if (!Directory.Exists(folderPath))
        {
            throw new DirectoryNotFoundException($"文件夹不存在：{folderPath}");
        }

        return Task.Run<IReadOnlyList<MediaItem>>(() =>
        {
            var items = new List<MediaItem>();

            foreach (var path in Directory.EnumerateFiles(folderPath))
            {
                cancellationToken.ThrowIfCancellationRequested();

                var extension = Path.GetExtension(path);

                MediaKind kind;
                if (ImageExtensions.Contains(extension))
                {
                    kind = MediaKind.Image;
                }
                else if (VideoExtensions.Contains(extension))
                {
                    kind = MediaKind.Video;
                }
                else
                {
                    continue;
                }

                items.Add(MediaItem.FromFile(path, kind));
            }

            return items
                .OrderBy(item => item.FileName, StringComparer.CurrentCultureIgnoreCase)
                .ToList();
        }, cancellationToken);
    }
}
