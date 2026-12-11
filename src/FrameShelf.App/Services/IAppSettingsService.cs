using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Application-level preferences stored outside any library.
/// </summary>
public interface IAppSettingsService
{
    AppSettings Current { get; }

    /// <summary>Loads the settings from disk; missing or unreadable files fall back to defaults.</summary>
    void Load();

    void Save();

    /// <summary>Moves the library to the top of the recent list, keeping at most ten entries.</summary>
    void AddRecentLibrary(Library library);

    void RemoveRecentLibrary(string rootPath);
}
