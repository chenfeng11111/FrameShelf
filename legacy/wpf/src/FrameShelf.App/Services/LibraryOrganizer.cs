using System.Data.Common;
using System.Globalization;
using System.IO;
using FrameShelf.App.Models;
using Microsoft.VisualBasic.FileIO;

namespace FrameShelf.App.Services;

/// <summary>
/// 资源库的文件夹级组织。文件夹就是资源库文件夹内的普通目录；移动文件时既会在磁盘上
/// 移动该文件，也会更新它的数据库记录。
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

    /// <summary>创建一个组织器，把删除的文件和文件夹移入回收站。</summary>
    public LibraryOrganizer()
        : this(RecycleFile, RecycleDirectory)
    {
    }

    /// <summary>创建一个组织器，用 <paramref name="deleteDirectory"/> 删除文件夹。仅供测试使用。</summary>
    internal LibraryOrganizer(Action<string> deleteDirectory)
        : this(RecycleFile, deleteDirectory)
    {
    }

    /// <summary>
    /// 创建一个组织器，由调用方显式指定文件和文件夹的删除方式。仅供测试使用。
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

                // 目录联接和符号链接可能指回目录树自身；它们会被列出，但不会进入其中。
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

        // 在 Windows 上，仅改变大小写的重命名会把目标报告为已存在，因为两个路径指向同一个
        // 文件夹；这种情况仍然必须放行。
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
            // 未能更新的记录不能指向已不存在的文件夹。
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
                // 被跳过或失败的文件也计为已处理：这个数字只表示列表中已有多少项完成本次操作，
                // 并不表示其中有多少项成功。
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

        // 在 Windows 上，仅改变大小写的重命名会把目标报告为已存在，因为两个路径指向同一个
        // 文件；这种情况仍然必须放行。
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

        // 列出文件夹和移动文件都属于磁盘操作，因此整批处理放在线程池上运行：
        // 重命名数百个文件不能让窗口卡住。存储层会自行串行化其工作，
        // 而调用方传入的 IProgress 负责把进度报告送回 UI 线程。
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

        // 先挑出可以重命名的记录。外部引用的文件不归我们改动，
        // 已经消失的文件也无法被赋予新名字，因此这两类都不纳入本次计划。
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

        // 用户输入的名称按扩展名各校验一次；追加的编号只会多出几个字符，
        // 而且下面在真正改动任何文件之前，还会把计划中的每个名称再校验一遍。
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

        // 在改动任何文件之前，会先把计划中的每个名称校验一遍，这样某个名称对它的扩展名来说
        // 过长时，会直接拒绝整批处理，而不是执行到一半才失败。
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

            // 该计划绝不会占用批次中后续文件仍持有的名称，
            // 已经使用目标名称的文件则保持不动；因此按这个顺序重命名
            // 既不会覆盖文件，也不会让两条记录共用同一路径。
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

        // 在应用之外被移动或删除的文件夹在磁盘上已经不存在，只剩记录，
        // 因此从资源库中移除该文件夹时不再触碰磁盘。
        if (Directory.Exists(fullPath))
        {
            // 先删除文件夹：之后若记录无法移除，它们会以「丢失」条目的
            // 形式继续显示；而如果先移除记录，磁盘上会留下
            // 已不属于资源库的文件。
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
                                // 已不在磁盘上的资源库文件是在应用之外被移动或删除的；
                                // 它只剩记录，因此可以和已删除的文件一样被移除。
                                if (File.Exists(path))
                                {
                                    _deleteFile(path);
                                }
                            }
                            catch (Exception exception) when (exception is FileNotFoundException
                                or DirectoryNotFoundException)
                            {
                                // 文件在存在性检查与删除之间消失了。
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

    /// <summary>报告批处理目前已经处理到媒体列表的多少。</summary>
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
                // 残留的缩略图只是一份未被使用的缓存。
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

        // Windows 保留第一个点之前的名称，因此“CON”和“CON.txt”都无效。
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
    /// 移动目录。Windows 会拒绝目标仅大小写不同的移动，因此这种重命名会先经由同一父目录下的
    /// 临时文件夹中转。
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

            // 仅改变大小写的重命名仍会把原路径视为已存在，因为两个名称指向同一个文件夹；
            // 这种情况下允许移回原位。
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
            // 文件夹会留在目标位置；错误会报告给调用方。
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

            // 仅改变大小写的重命名仍会把原路径视为已存在，因为两个名称指向同一个文件；
            // 这种情况下允许移回原位。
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
            // 文件会留在目标文件夹中；错误会报告给调用方。
            return false;
        }
    }

    /// <summary>
    /// 移动资源库中的文件并重写它的记录。当记录无法写入时，文件会被移回
    /// <paramref name="restorePath"/>，也就是操作前使用的名称，从而绝不会停留在
    /// 数据库不知晓的位置。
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
            // 未能更新的记录不能指向已不存在的文件。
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

    /// <summary>列出目录中的文件和文件夹名称，对该目录中文件做任何重命名时都必须避开这些名称。</summary>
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

    /// <summary>批量重命名中的一个文件：它的记录、当前所在位置以及它所属的文件夹。</summary>
    private sealed record BatchRenameEntry(MediaRecord Record, string SourcePath, string Folder);
}
