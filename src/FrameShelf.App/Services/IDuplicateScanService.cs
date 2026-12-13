using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Finds videos of one folder whose lengths are so close that they may be copies of each other.
/// </summary>
public interface IDuplicateScanService
{
    /// <summary>
    /// Compares the videos of <paramref name="scope"/> by their duration and returns the groups of
    /// suspected duplicates. Durations that were never read are measured first, one file at a time,
    /// and stored in the library; every failure is reported in the result instead of throwing, so a
    /// folder that contains broken videos still yields the groups of the videos that could be read.
    /// The thumbnails of the candidates are hashed as well (unless
    /// <see cref="DuplicateScanOptions.CompareThumbnails"/> is off), so the picture of two candidates
    /// can be compared on top of their length.
    /// </summary>
    /// <param name="library">The open library, used to resolve the stored paths.</param>
    /// <param name="store">The store of that library.</param>
    /// <param name="scope">The folder to compare; <see cref="MediaQuery.IncludeSubfolders"/> decides whether subfolders take part.</param>
    /// <param name="options">Tolerance and scope options of the comparison.</param>
    /// <param name="progress">Reports the measuring progress and the switch to grouping.</param>
    /// <param name="cancellationToken">Stops the scan; what was measured stays in the library.</param>
    Task<DuplicateScanResult> ScanAsync(
        Library library,
        ILibraryStore store,
        MediaQuery scope,
        DuplicateScanOptions options,
        IProgress<DuplicateScanProgress>? progress = null,
        CancellationToken cancellationToken = default);
}
