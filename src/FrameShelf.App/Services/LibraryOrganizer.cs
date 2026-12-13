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
    private const int MaxFileNameLength = 255;

    private static readonly IReadOnlySet<string> ReservedFileNames =
        new HashSet<string>(StringComparer.OrdinalIgnoreCase)
        {
            "CON", "PRN", "AUX", "NUL", "CLOCK$",
            "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
            "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"
        };

    private readonly Action<string> _deleteFile;
    private readonly Action<string> _deleteDirectory;

    /// <summary>Creates an organizer that sends deleted files and folders to the Recycle Bin.</summary>
    public LibraryOrganizer()
        : this(RecycleFile, RecycleDirectory)
    {
    }

    /// <summary>Creates an organizer that removes folders with <paramref name="deleteDirectory"/>. Intended for tests.</summary>
    internal LibraryOrganizer(Action<string> deleteDirectory)
        : this(RecycleFile, deleteDirectory)
    {
    }

    /// <summary>
    /// Creates an organizer with explicit file and folder removal. Intended for tests.
    /// </summary>
    internal LibraryOrganizer(Action<string> deleteFile, Action<string> deleteDirectory)
    {
        _deleteFile = deleteFile ?? throw new ArgumentNullException(nameof(deleteFile));
        _deleteDirectory = deleteDirectory ?? throw new ArgumentNullException(nameof(deleteDirectory));
    }

    private static void RecycleFile(string path) =>
        FileSystem.DeleteFile(path, UIOption.OnlyErrorDialogs, RecycleOption.SendToRecycleBin);

    private static void RecycleDirectory(string path) =>
        FileSystem.DeleteDirectory(path, UIOption.OnlyErrorDialogs, RecycleOption.SendToRecycleBin);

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
    public async Task<string> RenameFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        string newName,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        cancellationToken.ThrowIfCancellationRequested();

        var current = (folder ?? string.Empty).Trim();

        if (current.Length == 0)
        {
            throw new ArgumentException("请选择要重命名的文件夹。", nameof(folder));
        }

        var sourcePath = Path.GetFullPath(Path.Combine(library.RootPath, current));

        if (!library.TryGetRelativePath(sourcePath, out var relative)
            || relative == "."
            || !library.ContainsFolder(sourcePath))
        {
            throw new ArgumentException("目标文件夹不在资源库内。", nameof(folder));
        }

        var name = (newName ?? string.Empty).Trim();
        ValidateName(name);

        if (!Directory.Exists(sourcePath))
        {
            throw new DirectoryNotFoundException($"文件夹“{relative}”不存在。");
        }

        var parentPath = Path.GetDirectoryName(sourcePath) ?? library.RootPath;
        var targetPath = Path.GetFullPath(Path.Combine(parentPath, name));

        if (!library.ContainsFolder(targetPath))
        {
            throw new ArgumentException("目标文件夹不在资源库内。", nameof(newName));
        }

        // On Windows a rename that only changes the case reports the target as existing because
        // both paths point at the same folder; that case still has to be allowed.
        var caseOnlyChange = string.Equals(sourcePath, targetPath, StringComparison.OrdinalIgnoreCase);

        if (!caseOnlyChange && (Directory.Exists(targetPath) || File.Exists(targetPath)))
        {
            throw new InvalidOperationException($"文件夹“{name}”已存在。");
        }

        if (string.Equals(sourcePath, targetPath, StringComparison.Ordinal))
        {
            return relative;
        }

        try
        {
            MoveDirectory(sourcePath, targetPath);
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            throw new InvalidOperationException(
                $"无法重命名文件夹“{relative}”：{exception.Message}",
                exception);
        }

        if (!library.TryGetRelativePath(targetPath, out var renamed))
        {
            TryMoveDirectoryBack(targetPath, sourcePath);
            throw new InvalidOperationException("无法计算重命名后的文件夹路径。");
        }

        try
        {
            await store
                .RenameFolderAsync(relative, renamed, cancellationToken)
                .ConfigureAwait(false);

            return renamed;
        }
        catch (Exception exception)
        {
            // Records that could not be updated must not point at a folder that no longer exists.
            var restored = TryMoveDirectoryBack(targetPath, sourcePath);

            if (exception is OperationCanceledException)
            {
                throw;
            }

            throw new InvalidOperationException(
                restored
                    ? $"文件夹“{name}”的记录更新失败，已恢复原名：{exception.Message}"
                    : $"文件夹已改名为“{name}”，但记录更新失败，且无法恢复原名：{exception.Message}",
                exception);
        }
    }

    /// <inheritdoc />
    public async Task<MoveResult> MoveMediaAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string? targetFolder,
        IProgress<MediaOperationProgress>? progress = null,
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
        var completed = 0;
        var errors = new List<string>();

        progress?.Report(new MediaOperationProgress(records.Count, 0));

        foreach (var record in records)
        {
            cancellationToken.ThrowIfCancellationRequested();

            try
            {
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
            finally
            {
                // A skipped or failed file counts as handled too: the number only says how much of
                // the list is behind the operation, not how much of it succeeded.
                ReportProgress(progress, records.Count, ++completed);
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
    public async Task<string> RenameMediaAsync(
        Library library,
        ILibraryStore store,
        MediaRecord record,
        string newName,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(record);
        cancellationToken.ThrowIfCancellationRequested();

        if (record.LocationKind != MediaLocationKind.Library)
        {
            throw new InvalidOperationException("外部引用的文件保留在原位置，不能重命名。");
        }

        var baseName = (newName ?? string.Empty).Trim();
        var extension = Path.GetExtension(record.FileName);
        ValidateFileName(baseName, extension);

        var newFileName = baseName + extension;
        var sourcePath = Path.GetFullPath(record.ResolvePath(library.RootPath));

        if (!library.ContainsFile(sourcePath))
        {
            throw new ArgumentException("源文件不在资源库内。", nameof(record));
        }

        if (!File.Exists(sourcePath))
        {
            throw new FileNotFoundException($"文件“{record.FileName}”不存在。", sourcePath);
        }

        if (string.Equals(newFileName, record.FileName, StringComparison.Ordinal))
        {
            return record.StoredPath;
        }

        var directory = Path.GetDirectoryName(sourcePath) ?? library.RootPath;
        var targetPath = Path.GetFullPath(Path.Combine(directory, newFileName));

        if (!library.ContainsFile(targetPath))
        {
            throw new ArgumentException("目标文件不在资源库内。", nameof(newName));
        }

        // On Windows a rename that only changes the case reports the target as existing because
        // both paths point at the same file; that case still has to be allowed.
        var caseOnlyChange = string.Equals(sourcePath, targetPath, StringComparison.OrdinalIgnoreCase);

        if (!caseOnlyChange && Directory.Exists(targetPath))
        {
            throw new InvalidOperationException($"文件夹“{newFileName}”已存在。");
        }

        if (!caseOnlyChange && File.Exists(targetPath))
        {
            throw new InvalidOperationException($"文件“{newFileName}”已存在。");
        }

        return await RenameFileCoreAsync(
                library,
                store,
                record,
                sourcePath,
                targetPath,
                sourcePath,
                cancellationToken)
            .ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task<BatchRenameResult> RenameMediaBatchAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string newName,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(records);

        // Listing the folders and moving the files are disk work, so the whole batch runs on the
        // thread pool: renaming hundreds of files must not freeze the window. The store serialises
        // its own work, and the caller's IProgress brings the reports back to the UI thread.
        return Task.Run(
            () => RenameMediaBatchCoreAsync(library, store, records, newName, progress, cancellationToken),
            cancellationToken);
    }

    private async Task<BatchRenameResult> RenameMediaBatchCoreAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string newName,
        IProgress<MediaOperationProgress>? progress,
        CancellationToken cancellationToken)
    {
        var skipped = 0;
        var failed = 0;
        var renamed = 0;
        var completed = 0;
        var errors = new List<string>();
        var entries = new List<BatchRenameEntry>(records.Count);

        progress?.Report(new MediaOperationProgress(records.Count, 0));

        // The records that can be renamed at all. Referenced files are not ours to touch, and a
        // file that is already gone cannot take a name, so neither of them is part of the plan.
        foreach (var record in records)
        {
            cancellationToken.ThrowIfCancellationRequested();

            if (record.LocationKind != MediaLocationKind.Library)
            {
                skipped++;
                ReportProgress(progress, records.Count, ++completed);
                continue;
            }

            var sourcePath = Path.GetFullPath(record.ResolvePath(library.RootPath));

            if (!library.ContainsFile(sourcePath))
            {
                failed++;
                errors.Add($"{record.FileName}：源文件不在资源库内。");
                ReportProgress(progress, records.Count, ++completed);
                continue;
            }

            if (!File.Exists(sourcePath))
            {
                failed++;
                errors.Add($"{record.FileName}：文件不存在。");
                ReportProgress(progress, records.Count, ++completed);
                continue;
            }

            entries.Add(new BatchRenameEntry(
                record,
                sourcePath,
                Path.GetDirectoryName(sourcePath) ?? library.RootPath));
        }

        if (entries.Count == 0)
        {
            return new BatchRenameResult
            {
                SkippedCount = skipped,
                FailedCount = failed,
                Errors = errors
            };
        }

        var baseName = (newName ?? string.Empty).Trim();

        // The typed name is checked once per extension; the numbers only add a few characters,
        // and every planned name is checked again below before a single file is touched.
        foreach (var entry in entries)
        {
            ValidateFileName(baseName, Path.GetExtension(entry.Record.FileName));
        }

        var folderEntries = new Dictionary<string, IReadOnlyCollection<string>>(StringComparer.OrdinalIgnoreCase);

        foreach (var entry in entries)
        {
            if (!folderEntries.ContainsKey(entry.Folder))
            {
                folderEntries[entry.Folder] = ListEntryNames(entry.Folder);
            }
        }

        var sources = entries
            .Select(entry => new BatchRenameRules.Source(entry.Folder, entry.Record.FileName))
            .ToList();

        var targets = BatchRenameRules.BuildTargets(sources, baseName, folderEntries);

        // Every planned name is checked before a single file is touched, so a name that is too
        // long for its extension rejects the whole batch instead of failing halfway through.
        var targetPaths = new string[entries.Count];

        for (var index = 0; index < entries.Count; index++)
        {
            ValidateFileName(
                Path.GetFileNameWithoutExtension(targets[index].FileName),
                Path.GetExtension(targets[index].FileName));

            var targetPath = Path.GetFullPath(
                Path.Combine(entries[index].Folder, targets[index].FileName));

            if (!library.ContainsFile(targetPath))
            {
                throw new ArgumentException("目标文件不在资源库内。", nameof(newName));
            }

            targetPaths[index] = targetPath;
        }

        for (var index = 0; index < entries.Count; index++)
        {
            cancellationToken.ThrowIfCancellationRequested();

            // The plan never takes a name that a file further down the batch still holds, and a file
            // that already carries its target name is left alone; renaming in this order therefore
            // cannot overwrite a file or make two records share a path.
            if (string.Equals(entries[index].SourcePath, targetPaths[index], StringComparison.Ordinal))
            {
                renamed++;
                ReportProgress(progress, records.Count, ++completed);
                continue;
            }

            try
            {
                await RenameFileCoreAsync(
                        library,
                        store,
                        entries[index].Record,
                        entries[index].SourcePath,
                        targetPaths[index],
                        entries[index].SourcePath,
                        cancellationToken)
                    .ConfigureAwait(false);

                renamed++;
            }
            catch (OperationCanceledException)
            {
                throw;
            }
            catch (Exception exception) when (exception is InvalidOperationException
                or IOException
                or UnauthorizedAccessException
                or NotSupportedException
                or DbException)
            {
                failed++;
                errors.Add(exception.Message);
            }
            finally
            {
                ReportProgress(progress, records.Count, ++completed);
            }
        }

        return new BatchRenameResult
        {
            RenamedCount = renamed,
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

        // A folder that was moved or deleted outside the app is already gone from disk; only the
        // records are left, so the folder is removed from the library without touching the disk.
        if (Directory.Exists(fullPath))
        {
            // The folder goes first: records that cannot be removed afterwards stay visible as lost
            // entries, while removing the records first would leave files on disk that are no longer
            // part of the library.
            await Task.Run(() => DeleteDirectory(fullPath), cancellationToken).ConfigureAwait(false);
        }

        var removedIds = await store.RemoveMediaInFolderAsync(relative, cancellationToken).ConfigureAwait(false);
        DeleteThumbnails(library, removedIds);

        return removedIds.Count;
    }

    /// <inheritdoc />
    public Task<MediaRemovalResult> DeleteMediaFilesAsync(
        Library library,
        IReadOnlyList<MediaRecord> records,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(records);

        return Task.Run(
            () =>
            {
                var removableIds = new List<long>(records.Count);
                var failures = new List<string>();
                var completed = 0;

                progress?.Report(new MediaOperationProgress(records.Count, 0));

                foreach (var record in records)
                {
                    cancellationToken.ThrowIfCancellationRequested();

                    try
                    {
                        if (record.LocationKind == MediaLocationKind.Library)
                        {
                            var path = record.ResolvePath(library.RootPath);

                            try
                            {
                                // A library file that is no longer on disk was moved or deleted outside
                                // the app; only its record is left, so it is removable like a deleted one.
                                if (File.Exists(path))
                                {
                                    _deleteFile(path);
                                }
                            }
                            catch (Exception exception) when (exception is FileNotFoundException
                                or DirectoryNotFoundException)
                            {
                                // The file disappeared between the existence check and the deletion.
                            }
                            catch (Exception exception) when (exception is IOException
                                or UnauthorizedAccessException
                                or NotSupportedException)
                            {
                                failures.Add($"{record.FileName}：{exception.Message}");
                                continue;
                            }
                        }

                        removableIds.Add(record.Id);
                    }
                    finally
                    {
                        ReportProgress(progress, records.Count, ++completed);
                    }
                }

                return new MediaRemovalResult
                {
                    RemovableIds = removableIds,
                    Failures = failures
                };
            },
            cancellationToken);
    }

    /// <summary>Reports how much of a media list a batch operation has handled so far.</summary>
    private static void ReportProgress(
        IProgress<MediaOperationProgress>? progress,
        int total,
        int completed) =>
        progress?.Report(new MediaOperationProgress(total, completed));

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

    private static void ValidateFileName(string baseName, string extension)
    {
        if (baseName.Length == 0)
        {
            throw new ArgumentException("文件名不能为空。", nameof(baseName));
        }

        if (baseName.Length + extension.Length > MaxFileNameLength)
        {
            throw new ArgumentException(
                $"文件名不能超过 {MaxFileNameLength} 个字符。",
                nameof(baseName));
        }

        if (baseName is "." or "..")
        {
            throw new ArgumentException("文件名无效。", nameof(baseName));
        }

        if (baseName.EndsWith('.') || baseName.EndsWith(' '))
        {
            throw new ArgumentException("文件名不能以句点或空格结尾。", nameof(baseName));
        }

        if (baseName.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
        {
            throw new ArgumentException("文件名不能包含 \\ / : * ? \" < > | 等字符。", nameof(baseName));
        }

        // Windows reserves the name before the first dot, so "CON" and "CON.txt" are both invalid.
        var stem = baseName.Split('.', 2)[0];

        if (ReservedFileNames.Contains(stem))
        {
            throw new ArgumentException($"“{stem}”是 Windows 保留名称，不能用作文件名。", nameof(baseName));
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

    /// <summary>
    /// Moves a directory. Windows refuses a move whose target differs only in case, so such a rename
    /// hops through a temporary folder in the same parent.
    /// </summary>
    private static void MoveDirectory(string sourcePath, string targetPath)
    {
        if (string.Equals(sourcePath, targetPath, StringComparison.Ordinal))
        {
            return;
        }

        if (!string.Equals(sourcePath, targetPath, StringComparison.OrdinalIgnoreCase))
        {
            Directory.Move(sourcePath, targetPath);
            return;
        }

        var temporaryPath = targetPath + ".frameshelf-rename-" + Guid.NewGuid().ToString("N");
        Directory.Move(sourcePath, temporaryPath);

        try
        {
            Directory.Move(temporaryPath, targetPath);
        }
        catch (Exception exception)
        {
            if (!TryMoveDirectoryBack(temporaryPath, sourcePath))
            {
                throw new InvalidOperationException(
                    $"无法重命名文件夹，并且无法恢复原名；文件夹现在位于“{temporaryPath}”。",
                    exception);
            }

            throw;
        }
    }

    private static bool TryMoveDirectoryBack(string movedPath, string originalPath)
    {
        try
        {
            if (!Directory.Exists(movedPath))
            {
                return false;
            }

            // A case-only rename still sees the original path as existing, because both names point
            // at the same folder; moving it back is allowed in that case.
            var sameDirectory = string.Equals(movedPath, originalPath, StringComparison.OrdinalIgnoreCase);

            if (!sameDirectory && Directory.Exists(originalPath))
            {
                return false;
            }

            MoveDirectory(movedPath, originalPath);
            return true;
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            // The folder stays in the target location; the error is reported to the caller.
            return false;
        }
    }

    private static bool TryMoveBack(string movedPath, string originalPath)
    {
        try
        {
            if (!File.Exists(movedPath))
            {
                return false;
            }

            // A rename that only changed the case still sees the original path as existing, because
            // both names point at the same file; moving it back is allowed in that case.
            var sameFile = string.Equals(movedPath, originalPath, StringComparison.OrdinalIgnoreCase);

            if (!sameFile && File.Exists(originalPath))
            {
                return false;
            }

            File.Move(movedPath, originalPath);
            return true;
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // The file stays in the target folder; the error is reported to the caller.
            return false;
        }
    }

    /// <summary>
    /// Moves a library file and rewrites its record. When the record cannot be written, the file is
    /// moved back to <paramref name="restorePath"/> — the name it had before the operation — so it
    /// never ends up somewhere the database does not know about.
    /// </summary>
    private static async Task<string> RenameFileCoreAsync(
        Library library,
        ILibraryStore store,
        MediaRecord record,
        string sourcePath,
        string targetPath,
        string restorePath,
        CancellationToken cancellationToken)
    {
        var newFileName = Path.GetFileName(targetPath);

        try
        {
            File.Move(sourcePath, targetPath);
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            throw new InvalidOperationException(
                $"无法重命名“{record.FileName}”：{exception.Message}",
                exception);
        }

        try
        {
            if (!library.TryGetRelativePath(targetPath, out var storedPath))
            {
                throw new InvalidOperationException("无法计算重命名后的文件路径。");
            }

            await store
                .RenameMediaAsync(record.Id, storedPath, newFileName, cancellationToken)
                .ConfigureAwait(false);

            return storedPath;
        }
        catch (Exception exception)
        {
            // A record that could not be updated must not point at a file that is no longer there.
            var restored = TryMoveBack(targetPath, restorePath);

            if (exception is OperationCanceledException)
            {
                throw;
            }

            throw new InvalidOperationException(
                restored
                    ? $"文件“{newFileName}”的记录更新失败，已恢复原名：{exception.Message}"
                    : $"文件已改名为“{newFileName}”，但记录更新失败，且无法恢复原名：{exception.Message}",
                exception);
        }
    }

    /// <summary>Lists the file and folder names of a directory, which every rename of a file in it must avoid.</summary>
    private static IReadOnlyCollection<string> ListEntryNames(string directory)
    {
        try
        {
            return Directory
                .EnumerateFileSystemEntries(directory)
                .Select(Path.GetFileName)
                .OfType<string>()
                .ToList();
        }
        catch (Exception exception) when (exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException)
        {
            throw new InvalidOperationException(
                $"无法读取文件夹“{Path.GetFileName(directory)}”：{exception.Message}",
                exception);
        }
    }

    /// <summary>One file of a batch rename: its record, where it is now and the folder it lives in.</summary>
    private sealed record BatchRenameEntry(MediaRecord Record, string SourcePath, string Folder);
}
