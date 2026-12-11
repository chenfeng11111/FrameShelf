using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// An opened library: a folder that holds the media collection and all of its data.
/// </summary>
public sealed class Library
{
    public const string DataDirectoryName = ".frameshelf";
    public const string ManifestFileName = "library.json";
    public const string DatabaseFileName = "library.db";
    public const string ThumbnailDirectoryName = "thumbnails";

    /// <summary>Format version written by this build; libraries created by newer builds are rejected.</summary>
    public const int CurrentFormatVersion = 1;

    public Library(string rootPath, string name)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(rootPath);

        RootPath = Path.TrimEndingDirectorySeparator(Path.GetFullPath(rootPath));
        Name = name;
    }

    /// <summary>Absolute path of the library folder.</summary>
    public string RootPath { get; }

    public string Name { get; }

    /// <summary>Hidden directory that holds all library data.</summary>
    public string DataDirectory => Path.Combine(RootPath, DataDirectoryName);

    public string ManifestPath => Path.Combine(DataDirectory, ManifestFileName);

    public string DatabasePath => Path.Combine(DataDirectory, DatabaseFileName);

    public string ThumbnailDirectory => Path.Combine(DataDirectory, ThumbnailDirectoryName);

    public string ResolvePath(MediaRecord record) => record.ResolvePath(RootPath);

    /// <summary>
    /// Returns true when the path is inside the library folder and outside the data directory.
    /// </summary>
    public bool ContainsFile(string fullPath) =>
        TryGetRelativePath(fullPath, out var relative)
        && relative != "."
        && !IsDataPath(relative);

    /// <summary>
    /// Returns true when the path is the library folder itself or a folder inside it,
    /// excluding the data directory.
    /// </summary>
    public bool ContainsFolder(string fullPath) =>
        TryGetRelativePath(fullPath, out var relative)
        && !IsDataPath(relative);

    /// <summary>
    /// Gets the library-relative path of a file inside the library folder
    /// (for example <c>旅行\2024\a.jpg</c>). Returns false for paths outside the library.
    /// </summary>
    public bool TryGetRelativePath(string fullPath, out string relativePath)
    {
        relativePath = Path.GetRelativePath(RootPath, Path.GetFullPath(fullPath));

        if (Path.IsPathRooted(relativePath)
            || relativePath == ".."
            || relativePath.StartsWith(".." + Path.DirectorySeparatorChar, StringComparison.Ordinal))
        {
            relativePath = string.Empty;
            return false;
        }

        return true;
    }

    private static bool IsDataPath(string relativePath) =>
        relativePath.Equals(DataDirectoryName, StringComparison.OrdinalIgnoreCase)
        || relativePath.StartsWith(DataDirectoryName + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase);
}
