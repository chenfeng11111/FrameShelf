using System.IO;
using System.Text;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

internal sealed class TempDirectory : IDisposable
{
    public TempDirectory()
    {
        Path = System.IO.Path.Combine(
            System.IO.Path.GetTempPath(),
            "FrameShelf.Tests",
            Guid.NewGuid().ToString("N"));

        Directory.CreateDirectory(Path);
    }

    public string Path { get; }

    public string Combine(params string[] parts) =>
        System.IO.Path.Combine([Path, .. parts]);

    public string CreateFile(string relativePath, string content) =>
        CreateFile(relativePath, content, null);

    public string CreateFile(string relativePath, string content, DateTimeOffset? lastWriteTimeUtc) =>
        CreateFile(relativePath, Encoding.UTF8.GetBytes(content), lastWriteTimeUtc);

    public string CreateFile(string relativePath, byte[] content, DateTimeOffset? lastWriteTimeUtc = null)
    {
        var fullPath = Combine(relativePath);
        var directory = System.IO.Path.GetDirectoryName(fullPath);

        if (!string.IsNullOrEmpty(directory))
        {
            Directory.CreateDirectory(directory);
        }

        File.WriteAllBytes(fullPath, content);

        if (lastWriteTimeUtc is { } timestamp)
        {
            File.SetLastWriteTimeUtc(fullPath, timestamp.UtcDateTime);
        }

        return fullPath;
    }

    public void Dispose()
    {
        for (var attempt = 0; attempt < 3; attempt++)
        {
            try
            {
                if (Directory.Exists(Path))
                {
                    Directory.Delete(Path, recursive: true);
                }

                return;
            }
            catch (IOException)
            {
                Thread.Sleep(50);
            }
            catch (UnauthorizedAccessException)
            {
                Thread.Sleep(50);
            }
        }
    }
}

internal sealed class InlineProgress<T> : IProgress<T>
{
    public List<T> Values { get; } = [];

    public void Report(T value) => Values.Add(value);
}

internal static class TestLibrary
{
    public static async Task<Library> CreateAsync(
        TempDirectory workspace,
        string relativeRoot = "Library",
        string name = "测试资源库")
    {
        var service = new LibraryService();
        return await service.CreateAsync(workspace.Combine(relativeRoot), name);
    }

    public static async Task<SqliteLibraryStore> OpenStoreAsync(Library library)
    {
        var service = new LibraryService();
        var store = await service.OpenStoreAsync(library);
        return (SqliteLibraryStore)store;
    }
}

internal static class TestRecords
{
    public static MediaRecord Library(
        string storedPath,
        string fileName,
        long sizeBytes = 100,
        DateTimeOffset? lastWriteTime = null,
        DateTimeOffset? importedAt = null,
        int rating = 0,
        MediaKind kind = MediaKind.Image,
        long id = 0) => new()
    {
        Id = id,
        LocationKind = MediaLocationKind.Library,
        StoredPath = storedPath,
        Folder = System.IO.Path.GetDirectoryName(storedPath) ?? string.Empty,
        FileName = fileName,
        Kind = kind,
        SizeBytes = sizeBytes,
        LastWriteTime = lastWriteTime ?? new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
        ImportedAt = importedAt ?? new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
        Rating = rating
    };

    public static MediaRecord Referenced(
        string fullPath,
        long sizeBytes = 100,
        DateTimeOffset? lastWriteTime = null) => new()
    {
        LocationKind = MediaLocationKind.Referenced,
        StoredPath = fullPath,
        Folder = System.IO.Path.GetDirectoryName(fullPath) ?? string.Empty,
        FileName = System.IO.Path.GetFileName(fullPath),
        Kind = MediaKind.Image,
        SizeBytes = sizeBytes,
        LastWriteTime = lastWriteTime ?? new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
        ImportedAt = new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
        Rating = 0
    };
}
