using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Folder-level organisation of a library: listing and creating folders and moving library files between them.
/// </summary>
public interface ILibraryOrganizer
{
    /// <summary>
    /// Lists every folder inside the library folder as a library-relative path, including folders
    /// without media. The data directory is never included.
    /// </summary>
    IReadOnlyList<string> GetFolders(Library library);

    /// <summary>
    /// Creates a folder under <paramref name="parentFolder"/> (null or empty means the library root)
    /// and returns its library-relative path.
    /// </summary>
    Task<string> CreateFolderAsync(
        Library library,
        string? parentFolder,
        string name,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Renames a library folder on disk and rewrites the stored paths of the media inside it,
    /// including the media in its subfolders. <paramref name="newName"/> is the new folder name
    /// without any parent path. Returns the new library-relative folder path. The library root and
    /// the data directory cannot be renamed, and an existing target is rejected.
    /// </summary>
    Task<string> RenameFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        string newName,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Moves library files into <paramref name="targetFolder"/> (null or empty means the library root)
    /// and updates their records. Referenced files are left alone and counted as skipped.
    /// <paramref name="progress"/> receives the number of files handled, including skipped and failed
    /// ones, so a batch of hundreds of files can show how far it got.
    /// </summary>
    Task<MoveResult> MoveMediaAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string? targetFolder,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Renames a library file on disk and updates its record. <paramref name="newName"/> is the file
    /// name without its extension, which is kept unchanged. Returns the new library-relative path.
    /// Referenced files live outside the library and are rejected.
    /// </summary>
    Task<string> RenameMediaAsync(
        Library library,
        ILibraryStore store,
        MediaRecord record,
        string newName,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Renames several library files with one typed name, following the multi-selection rename of
    /// Windows Explorer: the first file, in the given order, keeps the typed name and the rest get
    /// " (2)", " (3)" …, each keeping its own extension, and a name that already ends in a
    /// parenthesised number continues from that number. A name that is still taken in the folder is
    /// skipped. Referenced files live outside the library and are counted as skipped; files that
    /// are missing from disk are reported as failures. <paramref name="progress"/> receives the
    /// number of records handled, including skipped and failed ones.
    /// </summary>
    Task<BatchRenameResult> RenameMediaBatchAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string newName,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Deletes a library folder with everything inside it — files and subfolders — and removes the
    /// records of the media it contained. Referenced files are never touched. A folder that is
    /// already gone from disk is removed from the library as well. Returns the number of removed
    /// records.
    /// </summary>
    Task<int> DeleteFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Deletes the library files of <paramref name="records"/> (to the Recycle Bin) so that their
    /// records can be removed. Files that are already gone from disk, and referenced files that are
    /// never touched, are treated as removable too; a file that exists but cannot be deleted is
    /// reported as a failure and keeps its record.
    /// <paramref name="progress"/> receives the number of records handled so far, including failed
    /// ones, because sending a large selection to the Recycle Bin takes a while per file.
    /// </summary>
    Task<MediaRemovalResult> DeleteMediaFilesAsync(
        Library library,
        IReadOnlyList<MediaRecord> records,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default);
}
