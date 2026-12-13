using System.Windows;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Helpers;

/// <summary>
/// Stable ids of the resizable dialogs whose size is remembered between sessions. The ids are
/// written into the settings file, so they must not change: renaming one forgets its size.
/// </summary>
public static class DialogSizeKeys
{
    public const string DuplicateVideos = "duplicateVideos";

    public const string ImportMedia = "importMedia";

    public const string MoveTo = "moveTo";

    public const string TagPicker = "tagPicker";
}

/// <summary>
/// Remembers the size of a resizable dialog: it opens with the size the user left it at, and the
/// size is written back when the dialog closes - so it survives a restart of the application.
/// The size is clamped with <see cref="WindowSizeRules"/> when it is applied, because the saved
/// value may have been stored on a larger screen.
/// </summary>
public static class DialogSizeMemory
{
    /// <summary>
    /// Gives <paramref name="window"/> its saved size and stores the size again when it closes.
    /// Call this after the window was constructed (its <c>MinWidth</c> / <c>MinHeight</c> are read)
    /// and before it is shown, so that it is still centered on its owner.
    /// </summary>
    public static void Attach(Window window, IAppSettingsService settings, string key)
    {
        ArgumentNullException.ThrowIfNull(window);
        ArgumentNullException.ThrowIfNull(settings);
        ArgumentException.ThrowIfNullOrWhiteSpace(key);

        ApplySavedSize(window, settings, key);

        window.Closing += (_, _) => RememberSize(window, settings, key);
    }

    private static void ApplySavedSize(Window window, IAppSettingsService settings, string key)
    {
        if (!TryGetSavedSize(settings, key, out var saved))
        {
            return;
        }

        var workArea = SystemParameters.WorkArea;

        if (!WindowSizeRules.TryClamp(
                saved.Width,
                saved.Height,
                window.MinWidth,
                window.MinHeight,
                Math.Max(window.MinWidth, workArea.Width),
                Math.Max(window.MinHeight, workArea.Height),
                out var width,
                out var height))
        {
            return;
        }

        window.Width = width;
        window.Height = height;
    }

    private static void RememberSize(Window window, IAppSettingsService settings, string key)
    {
        // A maximized window reports the maximized size in ActualWidth/ActualHeight; the size the
        // user would get after restoring it is what belongs in the settings.
        var maximized = window.WindowState == WindowState.Maximized;
        var width = maximized ? window.RestoreBounds.Width : window.ActualWidth;
        var height = maximized ? window.RestoreBounds.Height : window.ActualHeight;

        if (!WindowSizeRules.TryClamp(
                width,
                height,
                window.MinWidth,
                window.MinHeight,
                double.PositiveInfinity,
                double.PositiveInfinity,
                out var clampedWidth,
                out var clampedHeight))
        {
            return;
        }

        EnsureDialogSizes(settings.Current)[key] = new WindowSize
        {
            Width = clampedWidth,
            Height = clampedHeight
        };

        try
        {
            settings.Save();
        }
        catch (Exception)
        {
            // Preferences are best effort: a dialog that cannot write its size still closes.
        }
    }

    private static bool TryGetSavedSize(
        IAppSettingsService settings,
        string key,
        out WindowSize size)
    {
        size = null!;

        if (settings.Current.DialogSizes is not { } sizes
            || !sizes.TryGetValue(key, out var saved)
            || saved is null)
        {
            return false;
        }

        size = saved;
        return true;
    }

    private static Dictionary<string, WindowSize> EnsureDialogSizes(AppSettings settings)
    {
        if (settings.DialogSizes is { } sizes)
        {
            return sizes;
        }

        // A settings file that contained a null dictionary (or a settings instance built in a test)
        // still has to accept a new size.
        var created = new Dictionary<string, WindowSize>(StringComparer.OrdinalIgnoreCase);
        settings.DialogSizes = created;

        return created;
    }
}
