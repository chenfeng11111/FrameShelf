using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Imports media files into a library by copying them or by referencing them in place.
/// </summary>
public sealed class ImportService : IImportService
{
    private const int BatchSize = 100;
    private const int CopyBufferSize = 1024 * 1024;

    private readonly IFolderScanner _folderScanner;

    /// <summary>Creates the importer with the scanner used to enumerate folders.</summary>
    public ImportService(IFolderScanner folderScanner)
    {
        _folderScanner = folderScanner ?? throw new ArgumentNullException(nameof(folderScanner));
    }

    /// <inheritdoc />
    public async Task<IReadOnlyList<MediaItem>> EnumerateCandidatesAsync(
        IEnumerable<string> sourcePaths,
        bool recursive = true,
        CancellationToken cancellationToken = default)
    {
        var candidates = await EnumerateCandidatesCoreAsync(sourcePaths, recursive, cancellationToken)
            .ConfigureAwait(false);

        return candidates.Select(candidate => candidate.Item).ToList();
    }

    /// <inheritdoc />
    public Task<ImportResult> ImportAsync(
        Library library,
        ILibraryStore store,
        ImportRequest request,
        IProgress<ImportProgress>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(request);

        // Copying, hashing-free comparisons and SQLite writes must not run on the UI thread.
        return Task.Run(
            () => ImportCoreAsync(library, store, request, progress, cancellationToken),
            cancellationToken);
    }

    private async Task<ImportResult> ImportCoreAsync(
        Library library,
        ILibraryStore store,
        ImportRequest request,
        IProgress<ImportProgress>? progress,
        CancellationToken cancellationToken)
    {
        var candidates = await EnumerateCandidatesCoreAsync(
                request.SourcePaths,
                request.Recursive,
                cancellationToken)
            .ConfigureAwait(false);

        var plans = BuildPlans(library, request, candidates, cancellationToken);

        var totalBytes = plans.Where(plan => plan.NeedsTransfer).Sum(plan => plan.Item.SizeBytes);
        var totalFiles = plans.Count;
        var batch = new List<MediaRecord>(BatchSize);
        var errors = new List<string>();
        var processedFiles = 0;
        var copiedBytes = 0L;
        var importedCount = 0;
        var skippedCount = 0;
        var failedCount = 0;

        foreach (var plan in plans)
        {
            var fileName = plan.Item.FileName;

            try
            {
                cancellationToken.ThrowIfCancellationRequested();

                if (plan.NeedsTransfer)
                {
                    if (request.Mode == ImportMode.Move)
                    {
                        MoveFile(plan.Item.FilePath, plan.FullPath, cancellationToken);
                    }
                    else
                    {
                        await CopyFileAsync(
                                plan.Item.FilePath,
                                plan.FullPath,
                                plan.Item.LastWriteTime,
                                cancellationToken)
                            .ConfigureAwait(false);
                    }

                    copiedBytes += plan.Item.SizeBytes;
                }
                else if (plan.SourceLeftInPlace)
                {
                    errors.Add($"{fileName}：资源库中已有相同文件，原文件保留在原位置。");
                }

                var targetInfo = new FileInfo(plan.FullPath);
                batch.Add(new MediaRecord
                {
                    LocationKind = plan.LocationKind,
                    StoredPath = plan.StoredPath,
                    Folder = Path.GetDirectoryName(plan.StoredPath) ?? string.Empty,
                    FileName = Path.GetFileName(plan.StoredPath),
                    Kind = plan.Item.Kind,
                    SizeBytes = targetInfo.Length,
                    LastWriteTime = new DateTimeOffset(targetInfo.LastWriteTimeUtc),
                    ImportedAt = DateTimeOffset.UtcNow,
                    Rating = 0
                });

                if (batch.Count >= BatchSize)
                {
                    var flushed = await FlushAsync(store, batch, cancellationToken).ConfigureAwait(false);
                    importedCount += flushed.Inserted;
                    skippedCount += flushed.Skipped;
                }
            }
            catch (OperationCanceledException)
            {
                await FlushAsync(store, batch, CancellationToken.None).ConfigureAwait(false);
                throw;
            }
            catch (Exception exception) when (IsRecoverableFileError(exception))
            {
                failedCount++;
                errors.Add($"{fileName}：{exception.Message}");
            }
            finally
            {
                processedFiles++;
            }

            progress?.Report(new ImportProgress
            {
                ProcessedFiles = processedFiles,
                TotalFiles = totalFiles,
                CopiedBytes = copiedBytes,
                TotalBytes = totalBytes,
                CurrentFile = fileName
            });
        }

        try
        {
            var flushed = await FlushAsync(store, batch, cancellationToken).ConfigureAwait(false);
            importedCount += flushed.Inserted;
            skippedCount += flushed.Skipped;
        }
        catch (OperationCanceledException)
        {
            await FlushAsync(store, batch, CancellationToken.None).ConfigureAwait(false);
            throw;
        }

        if (request.Mode == ImportMode.Move)
        {
            // A folder that was cut into the library disappears from its old location once it is empty.
            RemoveEmptySourceDirectories(library, candidates);
        }

        return new ImportResult
        {
            ImportedCount = importedCount,
            SkippedCount = skippedCount,
            FailedCount = failedCount,
            Errors = errors
        };
    }

    private async Task<IReadOnlyList<Candidate>> EnumerateCandidatesCoreAsync(
        IEnumerable<string> sourcePaths,
        bool recursive,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(sourcePaths);

        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var candidates = new List<Candidate>();

        foreach (var sourcePath in sourcePaths)
        {
            cancellationToken.ThrowIfCancellationRequested();

            if (string.IsNullOrWhiteSpace(sourcePath))
            {
                continue;
            }

            string fullPath;

            try
            {
                fullPath = Path.GetFullPath(sourcePath);
            }
            catch (Exception exception) when (exception is ArgumentException or NotSupportedException or PathTooLongException)
            {
                continue;
            }

            if (Directory.Exists(fullPath))
            {
                IReadOnlyList<MediaItem> items;

                try
                {
                    items = await _folderScanner.ScanAsync(fullPath, recursive, cancellationToken)
                        .ConfigureAwait(false);
                }
                catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
                {
                    continue;
                }

                foreach (var item in items)
                {
                    cancellationToken.ThrowIfCancellationRequested();
                    AddCandidate(item, fullPath);
                }
            }
            else if (File.Exists(fullPath))
            {
                var kind = MediaFormats.GetKind(fullPath);

                if (kind is not null)
                {
                    AddCandidate(MediaItem.FromFile(fullPath, kind.Value), null);
                }
            }
        }

        return candidates;

        void AddCandidate(MediaItem item, string? sourceRoot)
        {
            if (!File.Exists(item.FilePath) || IsInsideDataDirectory(item.FilePath))
            {
                return;
            }

            var canonicalPath = Path.GetFullPath(item.FilePath);

            if (seen.Add(canonicalPath))
            {
                candidates.Add(new Candidate(item, sourceRoot));
            }
        }
    }

    private static List<ImportPlan> BuildPlans(
        Library library,
        ImportRequest request,
        IReadOnlyList<Candidate> candidates,
        CancellationToken cancellationToken)
    {
        var targetFolder = NormalizeTargetFolder(request.TargetFolder);
        var claimedTargets = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var plans = new List<ImportPlan>(candidates.Count);

        foreach (var candidate in candidates)
        {
            cancellationToken.ThrowIfCancellationRequested();

            var item = candidate.Item;

            if (library.ContainsFile(item.FilePath))
            {
                if (!library.TryGetRelativePath(item.FilePath, out var relativePath))
                {
                    continue;
                }

                var fullPath = Path.Combine(library.RootPath, relativePath);
                claimedTargets.Add(Path.GetFullPath(fullPath));

                plans.Add(new ImportPlan
                {
                    Item = item,
                    LocationKind = MediaLocationKind.Library,
                    StoredPath = relativePath,
                    FullPath = fullPath,
                    NeedsTransfer = false
                });

                continue;
            }

            if (request.Mode == ImportMode.Reference)
            {
                var fullPath = Path.GetFullPath(item.FilePath);

                plans.Add(new ImportPlan
                {
                    Item = item,
                    LocationKind = MediaLocationKind.Referenced,
                    StoredPath = fullPath,
                    FullPath = fullPath,
                    NeedsTransfer = false
                });

                continue;
            }

            var relativeTarget = BuildTargetRelativePath(candidate, targetFolder);
            var targetPath = Path.GetFullPath(Path.Combine(library.RootPath, relativeTarget));
            var targetInfo = new FileInfo(targetPath);
            var needsTransfer = true;
            var sourceLeftInPlace = false;

            if (targetInfo.Exists && IsSameFile(targetInfo, item))
            {
                // The identical file is already in the library. In move mode the original is kept:
                // a source file is only ever removed by moving it.
                needsTransfer = false;
                sourceLeftInPlace = request.Mode == ImportMode.Move;
            }
            else if (targetInfo.Exists || claimedTargets.Contains(targetPath))
            {
                targetPath = FindFreeTargetPath(targetPath, claimedTargets);
            }

            claimedTargets.Add(targetPath);

            if (!library.TryGetRelativePath(targetPath, out var storedPath))
            {
                throw new InvalidOperationException($"目标路径不在资源库内：{targetPath}");
            }

            plans.Add(new ImportPlan
            {
                Item = item,
                LocationKind = MediaLocationKind.Library,
                StoredPath = storedPath,
                FullPath = targetPath,
                NeedsTransfer = needsTransfer,
                SourceLeftInPlace = sourceLeftInPlace
            });
        }

        return plans;
    }

    private static string BuildTargetRelativePath(Candidate candidate, string targetFolder)
    {
        if (candidate.SourceRoot is { } sourceRoot)
        {
            var folderName = Path.GetFileName(Path.TrimEndingDirectorySeparator(sourceRoot));
            var relativePath = Path.GetRelativePath(sourceRoot, candidate.Item.FilePath);

            return Path.Combine(targetFolder, folderName, relativePath);
        }

        return Path.Combine(targetFolder, candidate.Item.FileName);
    }

    private static string NormalizeTargetFolder(string? targetFolder)
    {
        if (string.IsNullOrWhiteSpace(targetFolder))
        {
            return string.Empty;
        }

        var separators = new[] { Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar };
        var segments = targetFolder
            .Split(separators, StringSplitOptions.RemoveEmptyEntries)
            .Where(segment => segment is not "." and not "..")
            .ToArray();

        return segments.Length == 0 ? string.Empty : Path.Combine(segments);
    }

    private static bool IsSameFile(FileInfo targetInfo, MediaItem source) =>
        targetInfo.Length == source.SizeBytes
        && TruncateToSecond(targetInfo.LastWriteTimeUtc)
            == TruncateToSecond(source.LastWriteTime.ToUniversalTime());

    private static DateTime TruncateToSecond(DateTime value) =>
        new(value.Ticks - (value.Ticks % TimeSpan.TicksPerSecond), value.Kind);

    private static string FindFreeTargetPath(string desiredPath, HashSet<string> claimedTargets)
    {
        var directory = Path.GetDirectoryName(desiredPath) ?? string.Empty;
        var stem = Path.GetFileNameWithoutExtension(desiredPath);
        var extension = Path.GetExtension(desiredPath);

        for (var index = 1; ; index++)
        {
            var candidate = Path.Combine(
                directory,
                $"{stem} ({index.ToString(System.Globalization.CultureInfo.InvariantCulture)}){extension}");

            if (!File.Exists(candidate) && !claimedTargets.Contains(candidate))
            {
                return candidate;
            }
        }
    }

    private static async Task CopyFileAsync(
        string sourcePath,
        string targetPath,
        DateTime lastWriteTime,
        CancellationToken cancellationToken)
    {
        var targetDirectory = Path.GetDirectoryName(targetPath);

        if (!string.IsNullOrEmpty(targetDirectory))
        {
            Directory.CreateDirectory(targetDirectory);
        }

        var buffer = new byte[CopyBufferSize];

        try
        {
            await using (var source = new FileStream(
                             sourcePath,
                             FileMode.Open,
                             FileAccess.Read,
                             FileShare.Read,
                             CopyBufferSize,
                             FileOptions.Asynchronous | FileOptions.SequentialScan))
            await using (var target = new FileStream(
                             targetPath,
                             FileMode.CreateNew,
                             FileAccess.Write,
                             FileShare.None,
                             CopyBufferSize,
                             FileOptions.Asynchronous))
            {
                int read;

                while ((read = await source.ReadAsync(buffer.AsMemory(0, buffer.Length), cancellationToken)
                           .ConfigureAwait(false)) > 0)
                {
                    await target.WriteAsync(buffer.AsMemory(0, read), cancellationToken).ConfigureAwait(false);
                }
            }

            File.SetLastWriteTimeUtc(targetPath, lastWriteTime.ToUniversalTime());
        }
        catch
        {
            TryDelete(targetPath);
            throw;
        }
    }

    private static void MoveFile(string sourcePath, string targetPath, CancellationToken cancellationToken)
    {
        cancellationToken.ThrowIfCancellationRequested();

        var targetDirectory = Path.GetDirectoryName(targetPath);

        if (!string.IsNullOrEmpty(targetDirectory))
        {
            Directory.CreateDirectory(targetDirectory);
        }

        // File.Move never overwrites and keeps the timestamps; when it fails the source stays intact.
        File.Move(sourcePath, targetPath);
    }

    /// <summary>
    /// Deletes the folders of a move import that are empty afterwards, deepest first. Folders that
    /// still hold other files, and everything inside the library, are left alone.
    /// </summary>
    private static void RemoveEmptySourceDirectories(Library library, IReadOnlyList<Candidate> candidates)
    {
        var roots = candidates
            .Where(candidate => candidate.SourceRoot is not null)
            .Select(candidate => candidate.SourceRoot!)
            .Distinct(StringComparer.OrdinalIgnoreCase);

        foreach (var root in roots)
        {
            if (!Directory.Exists(root) || library.ContainsFolder(root))
            {
                continue;
            }

            List<string> directories;

            try
            {
                directories = [.. Directory.GetDirectories(root, "*", SearchOption.AllDirectories)];
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                continue;
            }

            directories.Add(root);

            foreach (var directory in directories.OrderByDescending(path => path.Length))
            {
                if (library.ContainsFolder(directory))
                {
                    continue;
                }

                try
                {
                    if (!Directory.EnumerateFileSystemEntries(directory).Any())
                    {
                        Directory.Delete(directory);
                    }
                }
                catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
                {
                    // The folder stays; it is not empty or cannot be removed.
                }
            }
        }
    }

    private static async Task<(int Inserted, int Skipped)> FlushAsync(
        ILibraryStore store,
        List<MediaRecord> batch,
        CancellationToken cancellationToken)
    {
        if (batch.Count == 0)
        {
            return (0, 0);
        }

        var inserted = await store.AddMediaAsync(batch.ToArray(), cancellationToken).ConfigureAwait(false);
        var skipped = batch.Count - inserted.Count;
        batch.Clear();

        return (inserted.Count, skipped);
    }

    private static bool IsRecoverableFileError(Exception exception) =>
        exception is IOException
            or UnauthorizedAccessException
            or NotSupportedException
            or System.Security.SecurityException;

    private static bool IsInsideDataDirectory(string path)
    {
        var separators = new[] { Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar };

        return path
            .Split(separators, StringSplitOptions.RemoveEmptyEntries)
            .Any(segment => string.Equals(segment, Library.DataDirectoryName, StringComparison.OrdinalIgnoreCase));
    }

    private static void TryDelete(string path)
    {
        try
        {
            if (File.Exists(path))
            {
                File.Delete(path);
            }
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // A leftover partial file is reported through the copy failure itself.
        }
    }

    private sealed record Candidate(MediaItem Item, string? SourceRoot);

    private sealed class ImportPlan
    {
        public required MediaItem Item { get; init; }

        public required MediaLocationKind LocationKind { get; init; }

        public required string StoredPath { get; init; }

        public required string FullPath { get; init; }

        /// <summary>True when the file has to be copied or moved to <see cref="FullPath"/>.</summary>
        public required bool NeedsTransfer { get; init; }

        /// <summary>True when a move was skipped because the library already holds an identical file.</summary>
        public bool SourceLeftInPlace { get; init; }
    }
}
