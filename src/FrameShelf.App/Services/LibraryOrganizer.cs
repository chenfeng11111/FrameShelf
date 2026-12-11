using System.Data.Common;
using System.Globalization;
using System.IO;
using FrameShelf.App.Models;
using Microsoft.VisualBasic.FileIO;

namespace FrameShelf.App.Services;

/// <summary>
/// Folder-level organisation of a library. Folders are ordinary directories inside the library
/// folder; moving a file moves it on disk and updates its database record.
/// </summary>
public sealed class LibraryOrganizer : ILibraryOrganizer
{
    private const int MaxFolderNameLength = 100;

    private readonly Action<string> _deleteDirectory;

    /// <summary>Creates an organizer that sends deleted folders to the Recycle Bin.</summary>
    public LibraryOrganizer()
        : this(static path => FileSystem.DeleteDirectory(
            path,
            UIOption.OnlyErrorDialogs,
            RecycleOption.SendToRecycleBin))
    {
    }

    /// <summary>Creates an organizer that removes folders with <paramref name="deleteDirectory"/>. Intended for tests.</summary>
    internal LibraryOrganizer(Action<string> deleteDirectory) =>
        _deleteDirectory = deleteDirectory ?? throw new ArgumentNullException(nameof(deleteDirectory));

    /// <inheritdoc />
    public IReadOnlyList<string> GetFolders(Library library)
    {
        ArgumentNullException.ThrowIfNull(library);

        var folders = new List<string>();
        var pending = new Stack<string>();
        pending.Push(library.RootPath);

        while (pending.Count > 0)
        {
            var current = pending.Pop();
            string[] directories;

            try
            {
                directories = Directory.GetDirectories(current);
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                continue;
            }

            foreach (var directory in directories)
            {
                var name = Path.GetFileName(directory);

                if (string.Equals(name, Library.DataDirectoryName, StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                if (!library.TryGetRelativePath(directory, out var relative) || relative == ".")
                {
                    continue;
                }

                folders.Add(relative);

                // Junctions and symbolic links can point back into the tree; they are listed but not entered.
                if ((File.GetAttributes(directory) & FileAttributes.ReparsePoint) == 0)
                {
                    pending.Push(directory);
                }
            }
        }

        folders.Sort(StringComparer.OrdinalIgnoreCase);
        return folders;
    }

    /// <inheritdoc />
    public Task<string> CreateFolderAsync(
        Library library,
        string? parentFolder,
        string name,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        cancellationToken.ThrowIfCancellationRequested();

        var trimmedName = (name ?? string.Empty).Trim();
        ValidateName(trimmedName);

        var parent = (parentFolder ?? string.Empty).Trim();
        var fullPath = Path.GetFullPath(Path.Combine(library.RootPath, parent, trimmedName));

        if (!library.ContainsFolder(fullPath))
        {
            throw new ArgumentException("目标文件夹不在资源库内。", nameof(parentFolder));
        }

        if (Directory.Exists(fullPath) || File.Exists(fullPath))
        {
            throw new InvalidOperationException($"文件夹“{trimmedName}”已存在。");
        }

        try
        {
            Directory.CreateDirectory(fullPath);
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            throw new InvalidOperationException($"无法创建文件夹“{trimmedName}”：{exception.Message}", exception);
        }

        library.TryGetRelativePath(fullPath, out var created);
        return Task.FromResult(created);
    }

    /// <inheritdoc />
    public async Task<MoveResult> MoveMediaAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string? targetFolder,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(records);

        var target = (targetFolder ?? string.Empty).Trim();
        var targetDirectory = Path.GetFullPath(Path.Combine(library.RootPath, target));

        if (!library.ContainsFolder(targetDirectory))
        {
            throw new ArgumentException("目标文件夹不在资源库内。", nameof(targetFolder));
        }

        if (!Directory.Exists(targetDirectory))
        {
            throw new DirectoryNotFoundException("目标文件夹不存在。");
        }

        var moved = 0;
        var skipped = 0;
        var failed = 0;
        var errors = new List<string>();

        foreach (var record in records)
        {
            cancellationToken.ThrowIfCancellationRequested();

            if (record.LocationKind != MediaLocationKind.Library)
            {
                skipped++;
                continue;
            }

            var sourcePath = Path.GetFullPath(record.ResolvePath(library.RootPath));
            var targetPath = Path.GetFullPath(Path.Combine(targetDirectory, record.FileName));

            if (string.Equals(sourcePath, targetPath, StringComparison.OrdinalIgnoreCase))
            {
                skipped++;
                continue;
            }

            if (!File.Exists(sourcePath))
            {
                failed++;
                errors.Add($"{record.FileName}：文件不存在。");
                continue;
            }

            try
            {
                if (File.Exists(targetPath))
                {
                    targetPath = FindFreeTargetPath(targetPath);
                }

                File.Move(sourcePath, targetPath);

                try
                {
                    library.TryGetRelativePath(targetPath, out var storedPath);
                    await store
                        .MoveMediaAsync(record.Id, storedPath, Path.GetDirectoryName(storedPath) ?? string.Empty, cancellationToken)
                        .ConfigureAwait(false);
                }
                catch (Exception)
                {
                    TryMoveBack(targetPath, sourcePath);
                    throw;
                }

                moved++;
            }
            catch (OperationCanceledException)
            {
                throw;
            }
            catch (Exception exception) when (exception is IOException
                or UnauthorizedAccessException
                or NotSupportedException
                or InvalidOperationException
                or DbException)
            {
                failed++;
                errors.Add($"{record.FileName}：{exception.Message}");
            }
        }

        return new MoveResult
        {
            MovedCount = moved,
            SkippedCount = skipped,
            FailedCount = failed,
            Errors = errors
        };
    }

    /// <inheritdoc />
    public async Task<int> DeleteFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);

        var target = (folder ?? string.Empty).Trim();

        if (target.Length == 0)
        {
            throw new ArgumentException("请选择要删除的文件夹。", nameof(folder));
        }

        var fullPath = Path.GetFullPath(Path.Combine(library.RootPath, target));

        if (!library.TryGetRelativePath(fullPath, out var relative)
            || relative == "."
            || !library.ContainsFolder(fullPath))
        {
            throw new ArgumentException("目标文件夹不在资源库内。", nameof(folder));
        }

        if (!Directory.Exists(fullPath))
        {
            throw new DirectoryNotFoundException("文件夹不存在。");
        }

        // The folder goes first: records that cannot be removed afterwards stay visible as lost
        // entries, while removing the records first would leave files on disk that are no longer
        // part of the library.
        await Task.Run(() => DeleteDirectory(fullPath), cancellationToken).ConfigureAwait(false);

        var removedIds = await store.RemoveMediaInFolderAsync(relative, cancellationToken).ConfigureAwait(false);
        DeleteThumbnails(library, removedIds);

        return removedIds.Count;
    }

    private void DeleteDirectory(string fullPath)
    {
        try
        {
            _deleteDirectory(fullPath);
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            throw new InvalidOperationException(
                $"无法删除文件夹“{Path.GetFileName(fullPath)}”：{exception.Message}。请确认其中的文件没有被其他程序占用。",
                exception);
        }
    }

    private static void DeleteThumbnails(Library library, IReadOnlyList<long> mediaIds)
    {
        foreach (var id in mediaIds)
        {
            var thumbnailPath = Path.Combine(
                library.ThumbnailDirectory,
                id.ToString(CultureInfo.InvariantCulture) + ".jpg");

            try
            {
                File.Delete(thumbnailPath);
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                // A thumbnail that stays behind is only unused cache.
            }
        }
    }

    private static void ValidateName(string name)
    {
        if (name.Length == 0)
        {
            throw new ArgumentException("文件夹名称不能为空。", nameof(name));
        }

        if (name.Length > MaxFolderNameLength)
        {
            throw new ArgumentException(
                $"文件夹名称不能超过 {MaxFolderNameLength} 个字符。",
                nameof(name));
        }

        if (name is "." or "..")
        {
            throw new ArgumentException("文件夹名称无效。", nameof(name));
        }

        if (name.EndsWith('.'))
        {
            throw new ArgumentException("文件夹名称不能以句点结尾。", nameof(name));
        }

        if (name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
        {
            throw new ArgumentException("文件夹名称不能包含 \\ / : * ? \" < > | 等字符。", nameof(name));
        }
    }

    private static string FindFreeTargetPath(string desiredPath)
    {
        var directory = Path.GetDirectoryName(desiredPath) ?? string.Empty;
        var stem = Path.GetFileNameWithoutExtension(desiredPath);
        var extension = Path.GetExtension(desiredPath);

        for (var index = 1; ; index++)
        {
            var candidate = Path.Combine(
                directory,
                $"{stem} ({index.ToString(CultureInfo.InvariantCulture)}){extension}");

            if (!File.Exists(candidate) && !Directory.Exists(candidate))
            {
                return candidate;
            }
        }
    }

    private static void TryMoveBack(string movedPath, string originalPath)
    {
        try
        {
            if (File.Exists(movedPath) && !File.Exists(originalPath))
            {
                File.Move(movedPath, originalPath);
            }
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // The file stays in the target folder; the error is reported to the caller.
        }
    }
}
