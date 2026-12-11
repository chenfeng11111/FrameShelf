using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Creates and opens libraries.
/// </summary>
public interface ILibraryService
{
    /// <summary>Returns true when the folder contains a library manifest.</summary>
    bool IsLibrary(string folderPath);

    /// <summary>
    /// Creates a library in the given folder: hidden data directory, manifest and initialized database.
    /// Throws <see cref="InvalidOperationException"/> when the folder already is a library.
    /// </summary>
    Task<Library> CreateAsync(string rootPath, string name, CancellationToken cancellationToken = default);

    /// <summary>
    /// Opens the library in the given folder and validates its format version.
    /// Throws <see cref="DirectoryNotFoundException"/> when no library exists there.
    /// </summary>
    Task<Library> OpenAsync(string rootPath, CancellationToken cancellationToken = default);

    /// <summary>Opens the library database, applying pending migrations.</summary>
    Task<ILibraryStore> OpenStoreAsync(Library library, CancellationToken cancellationToken = default);
}
