using System.IO;

namespace FrameShelf.App.Models;

/// <summary>
/// A single image or video discovered in the selected folder.
/// </summary>
public sealed class MediaItem
{
    public required string FilePath { get; init; }

    public required string FileName { get; init; }

    public required MediaKind Kind { get; init; }

    public long SizeBytes { get; init; }

    public DateTime LastWriteTime { get; init; }

    public string Extension => Path.GetExtension(FilePath).TrimStart('.').ToUpperInvariant();

    public string KindLabel => Kind == MediaKind.Image ? "图片" : "视频";

    public string SizeText => FormatSize(SizeBytes);

    public string LastWriteTimeText => LastWriteTime.ToString("yyyy-MM-dd HH:mm");

    public static MediaItem FromFile(string path, MediaKind kind)
    {
        var info = new FileInfo(path);

        return new MediaItem
        {
            FilePath = info.FullName,
            FileName = info.Name,
            Kind = kind,
            SizeBytes = info.Length,
            LastWriteTime = info.LastWriteTime
        };
    }

    private static string FormatSize(long bytes)
    {
        string[] units = ["B", "KB", "MB", "GB", "TB"];
        double value = bytes;
        var unit = 0;

        while (value >= 1024 && unit < units.Length - 1)
        {
            value /= 1024;
            unit++;
        }

        return unit == 0
            ? $"{bytes} {units[unit]}"
            : $"{value:0.#} {units[unit]}";
    }
}
