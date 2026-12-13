using System.IO;
using System.Runtime.CompilerServices;
using System.Text.Json;
using FrameShelf.App.Models;

[assembly: InternalsVisibleTo("FrameShelf.App.Tests")]

namespace FrameShelf.App.Services;

/// <summary>
/// Application settings stored as JSON under <c>%LOCALAPPDATA%\FrameShelf\settings.json</c>.
/// </summary>
public sealed class AppSettingsService : IAppSettingsService
{
    private const int MaxRecentLibraries = 10;

    /// <summary>Upper bound for a stored dialog size: anything larger is a corrupted value.</summary>
    private const double MaxStoredWindowSize = 100_000;

    /// <summary>Width of one splitter of the main window, in device-independent pixels.</summary>
    private const double SplitterWidth = 5;

    private static readonly JsonSerializerOptions SettingsJsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        WriteIndented = true
    };

    private readonly string _settingsPath;
    private AppSettings _current = new();

    /// <summary>Creates a service that uses the default per-user settings file.</summary>
    public AppSettingsService()
        : this(GetDefaultSettingsPath())
    {
    }

    /// <summary>Creates a service that stores its settings at the given path. Intended for tests.</summary>
    internal AppSettingsService(string settingsPath)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(settingsPath);
        _settingsPath = Path.GetFullPath(settingsPath);
    }

    /// <inheritdoc />
    public AppSettings Current => _current;

    /// <inheritdoc />
    public void Load()
    {
        AppSettings loaded;

        try
        {
            loaded = ReadSettings();
        }
        catch (Exception)
        {
            MoveToBadFile();
            loaded = new AppSettings();
        }

        CopyInto(_current, loaded);
    }

    /// <inheritdoc />
    public void Save()
    {
        var directory = Path.GetDirectoryName(_settingsPath)
            ?? throw new InvalidOperationException("设置文件路径无效。");

        Directory.CreateDirectory(directory);

        var tempPath = Path.Combine(
            directory,
            "." + Path.GetFileName(_settingsPath) + "." + Guid.NewGuid().ToString("N") + ".tmp");

        try
        {
            var json = JsonSerializer.Serialize(_current, SettingsJsonOptions);
            File.WriteAllText(tempPath, json);
            File.Move(tempPath, _settingsPath, overwrite: true);
        }
        finally
        {
            try
            {
                if (File.Exists(tempPath))
                {
                    File.Delete(tempPath);
                }
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                // Best effort cleanup of the temporary file.
            }
        }
    }

    /// <inheritdoc />
    public void AddRecentLibrary(Library library)
    {
        ArgumentNullException.ThrowIfNull(library);

        _current.RecentLibraries.RemoveAll(entry =>
            string.Equals(entry.Path, library.RootPath, StringComparison.OrdinalIgnoreCase));

        _current.RecentLibraries.Insert(0, new RecentLibrary
        {
            Path = library.RootPath,
            Name = library.Name,
            LastOpened = DateTimeOffset.UtcNow
        });

        if (_current.RecentLibraries.Count > MaxRecentLibraries)
        {
            _current.RecentLibraries.RemoveRange(
                MaxRecentLibraries,
                _current.RecentLibraries.Count - MaxRecentLibraries);
        }
    }

    /// <inheritdoc />
    public void RemoveRecentLibrary(string rootPath)
    {
        if (string.IsNullOrWhiteSpace(rootPath))
        {
            return;
        }

        _current.RecentLibraries.RemoveAll(entry =>
            string.Equals(entry.Path, rootPath, StringComparison.OrdinalIgnoreCase));
    }

    private static string GetDefaultSettingsPath() =>
        Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "FrameShelf",
            "settings.json");

    private AppSettings ReadSettings()
    {
        if (!File.Exists(_settingsPath))
        {
            return new AppSettings();
        }

        var json = File.ReadAllText(_settingsPath);
        var settings = JsonSerializer.Deserialize<AppSettings>(json, SettingsJsonOptions);

        if (settings is null)
        {
            throw new InvalidDataException("设置文件为空。");
        }

        Sanitize(settings);
        return settings;
    }

    private static void Sanitize(AppSettings settings)
    {
        settings.WindowWidth = SanitizeSize(settings.WindowWidth, 1320, 800);
        settings.WindowHeight = SanitizeSize(settings.WindowHeight, 840, 500);

        settings.WindowLeft = SanitizeCoordinate(settings.WindowLeft);
        settings.WindowTop = SanitizeCoordinate(settings.WindowTop);

        MigrateLegacyColumnWidths(settings);
        (settings.LeftColumnRatio, settings.RightColumnRatio) =
            ColumnRatios.Normalize(settings.LeftColumnRatio, settings.RightColumnRatio);

        settings.DuplicatePreviewRatio = SanitizeRange(
            settings.DuplicatePreviewRatio,
            AppSettings.MinDuplicatePreviewRatio,
            AppSettings.MaxDuplicatePreviewRatio,
            AppSettings.DefaultDuplicatePreviewRatio);

        settings.LeftTopRatio = SanitizeRatio(settings.LeftTopRatio);
        settings.RightTopRatio = SanitizeRatio(settings.RightTopRatio);
        settings.ItemsPerRow = BrowseZoom.Clamp(settings.ItemsPerRow);

        if (settings.FfmpegPath is not null && settings.FfmpegPath.Length == 0)
        {
            settings.FfmpegPath = null;
        }

        settings.PlaybackRate = PlaybackRates.Normalize(settings.PlaybackRate);
        settings.RatingNote = RatingNoteRules.Normalize(settings.RatingNote);

        if (settings.ThumbnailCacheLimitBytes < 0)
        {
            settings.ThumbnailCacheLimitBytes = AppSettings.DefaultThumbnailCacheLimitBytes;
        }

        settings.RecentLibraries ??= [];

        var sanitizedRecent = new List<RecentLibrary>(Math.Min(settings.RecentLibraries.Count, MaxRecentLibraries));

        foreach (var entry in settings.RecentLibraries)
        {
            if (entry is null || string.IsNullOrWhiteSpace(entry.Path))
            {
                continue;
            }

            sanitizedRecent.Add(new RecentLibrary
            {
                Path = entry.Path,
                Name = entry.Name ?? string.Empty,
                LastOpened = entry.LastOpened
            });

            if (sanitizedRecent.Count == MaxRecentLibraries)
            {
                break;
            }
        }

        settings.RecentLibraries = sanitizedRecent;
        settings.DialogSizes = SanitizeDialogSizes(settings.DialogSizes);
    }

    /// <summary>
    /// Keeps the dialog sizes that can be applied at all. A size that no longer fits the screen is
    /// not rejected here: the work area is only known when the dialog is opened, so the clamp
    /// happens there.
    /// </summary>
    private static Dictionary<string, WindowSize> SanitizeDialogSizes(
        Dictionary<string, WindowSize>? sizes)
    {
        var sanitized = new Dictionary<string, WindowSize>(StringComparer.OrdinalIgnoreCase);

        if (sizes is null)
        {
            return sanitized;
        }

        foreach (var (key, size) in sizes)
        {
            if (string.IsNullOrWhiteSpace(key) || size is null)
            {
                continue;
            }

            if (!IsUsableSize(size.Width) || !IsUsableSize(size.Height))
            {
                continue;
            }

            sanitized[key.Trim()] = new WindowSize
            {
                Width = size.Width,
                Height = size.Height
            };
        }

        return sanitized;
    }

    private static bool IsUsableSize(double value) =>
        double.IsFinite(value) && value > 0 && value <= MaxStoredWindowSize;

    /// <summary>
    /// Converts the pixel widths of older settings files into shares. The columns share the window
    /// width minus the two five-pixel splitters; the border of the window is ignored, which can move
    /// a converted column by a few pixels. The pixel values are cleared so that only shares are
    /// written back.
    /// </summary>
    private static void MigrateLegacyColumnWidths(AppSettings settings)
    {
        var shared = Math.Max(1, settings.WindowWidth - (2 * SplitterWidth));

        if (settings.LeftColumnWidth is { } left)
        {
            settings.LeftColumnRatio = left / shared;
        }

        if (settings.RightColumnWidth is { } right)
        {
            settings.RightColumnRatio = right / shared;
        }

        settings.LeftColumnWidth = null;
        settings.RightColumnWidth = null;
    }

    private static double SanitizeRange(double value, double minimum, double maximum, double defaultValue) =>
        double.IsFinite(value) ? Math.Clamp(value, minimum, maximum) : defaultValue;

    private static double SanitizeSize(double value, double defaultValue, double minimum) =>
        double.IsFinite(value) ? Math.Max(value, minimum) : defaultValue;

    private static void CopyInto(AppSettings target, AppSettings source)
    {
        target.WindowWidth = source.WindowWidth;
        target.WindowHeight = source.WindowHeight;
        target.WindowLeft = source.WindowLeft;
        target.WindowTop = source.WindowTop;
        target.WindowMaximized = source.WindowMaximized;
        target.LeftColumnRatio = source.LeftColumnRatio;
        target.RightColumnRatio = source.RightColumnRatio;
        target.DuplicatePreviewRatio = source.DuplicatePreviewRatio;
        target.LeftTopRatio = source.LeftTopRatio;
        target.RightTopRatio = source.RightTopRatio;
        target.ItemsPerRow = source.ItemsPerRow;
        target.FfmpegPath = source.FfmpegPath;
        target.PlaybackRate = source.PlaybackRate;
        target.RatingNote = source.RatingNote;
        target.ThumbnailCacheLimitBytes = source.ThumbnailCacheLimitBytes;
        target.RecentLibraries = source.RecentLibraries;
        target.DialogSizes = source.DialogSizes;
    }

    private static double SanitizeRatio(double value, double defaultValue = 0.6) =>
        double.IsFinite(value) ? Math.Clamp(value, 0.15, 0.85) : defaultValue;

    private static double? SanitizeCoordinate(double? value) =>
        value is { } coordinate && double.IsFinite(coordinate) ? coordinate : null;

    private void MoveToBadFile()
    {
        try
        {
            if (File.Exists(_settingsPath))
            {
                File.Move(_settingsPath, _settingsPath + ".bad", overwrite: true);
            }
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // The corrupt file is ignored even when it cannot be moved aside.
        }
    }
}
