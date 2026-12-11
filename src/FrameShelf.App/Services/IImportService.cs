using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Imports media files into a library, either by copying them into the library folder or by referencing them in place.
/// </summary>
public interface IImportService
{
    /// <summary>
    /// Lists the supported media files found in the given files and folders, without importing them.
    /// Unsupported files and everything inside a library data directory are left out.
    /// </summary>
    Task<IReadOnlyList<MediaItem>> EnumerateCandidatesAsync(
        IEnumerable<string> sourcePaths,
        bool recursive = true,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Imports the media files found in <see cref="ImportRequest.SourcePaths"/>.
    /// Items already registered in the library are skipped. When cancelled, the items imported so far stay in the library.
    /// </summary>
    Task<ImportResult> ImportAsync(
        Library library,
        ILibraryStore store,
        ImportRequest request,
        IProgress<ImportProgress>? progress = null,
        CancellationToken cancellationToken = default);
}
