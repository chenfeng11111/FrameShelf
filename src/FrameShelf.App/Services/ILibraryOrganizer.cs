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
    /// Moves library files into <paramref name="targetFolder"/> (null or empty means the library root)
    /// and updates their records. Referenced files are left alone and counted as skipped.
    /// </summary>
    Task<MoveResult> MoveMediaAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string? targetFolder,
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
    /// Deletes a library folder with everything inside it — files and subfolders — and removes the
    /// records of the media it contained. Referenced files are never touched. Returns the number of
    /// removed records.
    /// </summary>
    Task<int> DeleteFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        CancellationToken cancellationToken = default);
}
