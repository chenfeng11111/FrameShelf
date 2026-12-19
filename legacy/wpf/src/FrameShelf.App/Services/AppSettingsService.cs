using System.IO;
using System.Runtime.CompilerServices;
using System.Text.Json;
using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

[assembly: InternalsVisibleTo("FrameShelf.App.Tests")]

namespace FrameShelf.App.Services;

/// <summary>
/// 以 JSON 形式存储在 <c>%LOCALAPPDATA%\FrameShelf\settings.json</c> 下的应用设置。
/// </summary>
public sealed class AppSettingsService : IAppSettingsService
{
    private const int MaxRecentLibraries = 10;

    /// <summary>存储的弹窗尺寸上限：超过该值即视为损坏的值。</summary>
    private const double MaxStoredWindowSize = 100_000;

    /// <summary>主窗口单个分隔条的宽度，单位为设备无关像素。</summary>
    private const double SplitterWidth = 5;

    private static readonly JsonSerializerOptions SettingsJsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        WriteIndented = true
    };

    private readonly string _settingsPath;
    private AppSettings _current = new();

    /// <summary>创建一个使用默认的按用户设置文件的服务。</summary>
    public AppSettingsService()
        : this(GetDefaultSettingsPath())
    {
    }

    /// <summary>创建一个将设置存储到指定路径的服务。仅供测试使用。</summary>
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
                // 尽力清理临时文件。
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

        settings.DuplicateToleranceMs =
            DuplicateScanRules.ResolveTolerance(settings.DuplicateToleranceMs).ToleranceMs;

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
    /// 只保留那些至少还能应用的弹窗尺寸。已不再适合屏幕的尺寸不会在这里被拒绝：
    /// 工作区只有在弹窗打开时才能确定，因此范围限制在那里进行。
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
    /// 把旧版设置文件中的像素宽度转换为占比。各栏位共享的宽度等于窗口宽度减去两个 5 像素分隔条；
    /// 窗口边框被忽略，这会让转换后的栏位偏移几个像素。像素值会被清空，
    /// 以便回写时只写入占比。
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
        target.DuplicateToleranceMs = source.DuplicateToleranceMs;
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
            // 即使损坏的文件无法挪到一边，它也会被忽略。
        }
    }
}
