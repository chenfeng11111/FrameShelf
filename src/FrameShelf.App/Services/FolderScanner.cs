using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Enumerates supported image and video files. Used to collect import candidates; it never enters a library data directory.
/// </summary>
public sealed class FolderScanner : IFolderScanner
{
    public Task<IReadOnlyList<MediaItem>> ScanAsync(
        string folderPath,
        bool recursive = true,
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

            foreach (var path in EnumerateFiles(folderPath, recursive, cancellationToken))
            {
                var kind = MediaFormats.GetKind(path);

                if (kind is null)
                {
                    continue;
                }

                items.Add(MediaItem.FromFile(path, kind.Value));
            }

            return items
                .OrderBy(item => item.FileName, StringComparer.CurrentCultureIgnoreCase)
                .ToList();
        }, cancellationToken);
    }

    private static IEnumerable<string> EnumerateFiles(
        string folderPath,
        bool recursive,
        CancellationToken cancellationToken)
    {
        var pending = new Stack<string>();
        pending.Push(folderPath);

        while (pending.Count > 0)
        {
            cancellationToken.ThrowIfCancellationRequested();

            var current = pending.Pop();

            foreach (var file in EnumerateSafely(() => Directory.EnumerateFiles(current)))
            {
                cancellationToken.ThrowIfCancellationRequested();
                yield return file;
            }

            if (!recursive)
            {
                continue;
            }

            foreach (var directory in EnumerateSafely(() => Directory.EnumerateDirectories(current)))
            {
                var name = Path.GetFileName(directory);

                if (string.Equals(name, Library.DataDirectoryName, StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                pending.Push(directory);
            }
        }
    }

    private static IEnumerable<string> EnumerateSafely(Func<IEnumerable<string>> enumerate)
    {
        try
        {
            return enumerate().ToList();
        }
        catch (UnauthorizedAccessException)
        {
            return [];
        }
        catch (DirectoryNotFoundException)
        {
            return [];
        }
        catch (IOException)
        {
            return [];
        }
    }
}
