using System.IO;
using System.Text.Json;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Creates and opens libraries stored in a folder. The service keeps no state and is thread-safe.
/// </summary>
public sealed class LibraryService : ILibraryService
{
    private static readonly JsonSerializerOptions ManifestJsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        WriteIndented = true
    };

    /// <inheritdoc />
    public bool IsLibrary(string folderPath)
    {
        if (string.IsNullOrWhiteSpace(folderPath))
        {
            return false;
        }

        try
        {
            var manifestPath = Path.Combine(
                Path.GetFullPath(folderPath),
                Library.DataDirectoryName,
                Library.ManifestFileName);

            return File.Exists(manifestPath);
        }
        catch (Exception exception) when (exception is ArgumentException or IOException or UnauthorizedAccessException or NotSupportedException)
        {
            return false;
        }
    }

    /// <inheritdoc />
    public async Task<Library> CreateAsync(
        string rootPath,
        string name,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(rootPath);

        cancellationToken.ThrowIfCancellationRequested();

        var fullRootPath = Path.TrimEndingDirectorySeparator(Path.GetFullPath(rootPath));

        if (IsLibrary(fullRootPath))
        {
            throw new InvalidOperationException("该文件夹已经是资源库。");
        }

        var trimmedName = (name ?? string.Empty).Trim();

        if (trimmedName.Length == 0)
        {
            trimmedName = Path.GetFileName(fullRootPath);

            if (trimmedName.Length == 0)
            {
                trimmedName = fullRootPath;
            }
        }

        Directory.CreateDirectory(fullRootPath);

        var library = new Library(fullRootPath, trimmedName);
        Directory.CreateDirectory(library.DataDirectory);
        SetHidden(library.DataDirectory);

        var manifest = new LibraryManifest
        {
            FormatVersion = Library.CurrentFormatVersion,
            Name = trimmedName,
            CreatedAt = DateTimeOffset.UtcNow
        };

        var json = JsonSerializer.Serialize(manifest, ManifestJsonOptions);
        await File.WriteAllTextAsync(library.ManifestPath, json, cancellationToken).ConfigureAwait(false);

        using var store = new SqliteLibraryStore(library);
        await store.InitializeAsync(cancellationToken).ConfigureAwait(false);

        return library;
    }

    /// <inheritdoc />
    public async Task<Library> OpenAsync(string rootPath, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(rootPath);

        cancellationToken.ThrowIfCancellationRequested();

        var fullRootPath = Path.TrimEndingDirectorySeparator(Path.GetFullPath(rootPath));

        if (!IsLibrary(fullRootPath))
        {
            throw new DirectoryNotFoundException("该文件夹不是资源库。");
        }

        var manifestPath = Path.Combine(fullRootPath, Library.DataDirectoryName, Library.ManifestFileName);
        LibraryManifest? manifest;

        try
        {
            var json = await File.ReadAllTextAsync(manifestPath, cancellationToken).ConfigureAwait(false);
            manifest = JsonSerializer.Deserialize<LibraryManifest>(json, ManifestJsonOptions);
        }
        catch (Exception exception) when (exception is JsonException or NotSupportedException or IOException or UnauthorizedAccessException)
        {
            throw new InvalidOperationException("资源库标识文件已损坏。", exception);
        }

        if (manifest is null)
        {
            throw new InvalidOperationException("资源库标识文件已损坏。");
        }

        if (manifest.FormatVersion > Library.CurrentFormatVersion)
        {
            throw new InvalidOperationException("该资源库由更新版本的 FrameShelf 创建，无法打开。");
        }

        if (manifest.FormatVersion < Library.CurrentFormatVersion)
        {
            throw new InvalidOperationException("该资源库的格式版本不受支持。");
        }

        var name = string.IsNullOrWhiteSpace(manifest.Name)
            ? Path.GetFileName(fullRootPath)
            : manifest.Name;

        var library = new Library(fullRootPath, name);

        using var store = new SqliteLibraryStore(library);
        await store.InitializeAsync(cancellationToken).ConfigureAwait(false);

        return library;
    }

    /// <inheritdoc />
    public async Task<ILibraryStore> OpenStoreAsync(
        Library library,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(library);

        var store = new SqliteLibraryStore(library);

        try
        {
            await store.InitializeAsync(cancellationToken).ConfigureAwait(false);
            return store;
        }
        catch
        {
            store.Dispose();
            throw;
        }
    }

    private static void SetHidden(string directoryPath)
    {
        try
        {
            var attributes = File.GetAttributes(directoryPath);
            File.SetAttributes(directoryPath, attributes | FileAttributes.Hidden);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // Hiding is best effort: a library must remain usable on file systems without the attribute.
        }
    }
}
