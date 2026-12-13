using System.Windows;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Helpers;

/// <summary>
/// 可调整大小、且尺寸会在会话之间被记住的弹窗所使用的稳定 id。这些 id 会被写入设置文件，
/// 因此不能修改：一旦重命名，其尺寸就会被遗忘。
/// </summary>
public static class DialogSizeKeys
{
    public const string DuplicateVideos = "duplicateVideos";

    public const string ImportMedia = "importMedia";

    public const string MoveTo = "moveTo";

    public const string TagPicker = "tagPicker";
}

/// <summary>
/// 记住可调整大小的弹窗的尺寸：弹窗会以用户上次留下的尺寸打开，并在关闭时把尺寸写回——
/// 因此该尺寸能跨应用程序重启保留。应用尺寸时会用 <see cref="WindowSizeRules"/> 进行裁剪，
/// 因为保存的值可能来自更大的屏幕。
/// </summary>
public static class DialogSizeMemory
{
    /// <summary>
    /// 让 <paramref name="window"/> 使用其已保存的尺寸，并在其关闭时再次保存尺寸。
    /// 请在窗口构造完成之后（此时已读取其 <c>MinWidth</c> / <c>MinHeight</c>）、显示之前调用，
    /// 这样它仍能相对其所有者居中。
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
        // 最大化的窗口在 ActualWidth/ActualHeight 中报告的是最大化后的尺寸；应当写入设置的
        // 是用户还原后得到的尺寸。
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
            // 首选项写入尽力而为：无法写入自身尺寸的弹窗仍然会关闭。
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

        // 即使设置文件中包含一个为 null 的字典（或测试中构造的设置实例），
        // 也仍然必须能够接受新尺寸。
        var created = new Dictionary<string, WindowSize>(StringComparer.OrdinalIgnoreCase);
        settings.DialogSizes = created;

        return created;
    }
}
