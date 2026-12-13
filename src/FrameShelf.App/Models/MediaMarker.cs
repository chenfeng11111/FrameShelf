namespace FrameShelf.App.Models;

/// <summary>
/// 视频上的进度标记（书签）：以毫秒表示的位置，外加可选的一行备注。标记属于单个媒体项，
/// 保存在资源库数据库中。
/// </summary>
public sealed class MediaMarker
{
    /// <summary>标记保留的最长备注；更长的输入在保存时会被截断。</summary>
    public const int MaxNoteLength = 200;

    public long Id { get; init; }

    public long MediaId { get; init; }

    /// <summary>从视频开头算起的位置，单位为毫秒；绝不会为负数。</summary>
    public long PositionMs { get; init; }

    /// <summary>显示在标记旁边的可选备注；标记只用来记录时间点时为空白。</summary>
    public string Note { get; init; } = string.Empty;

    public DateTimeOffset CreatedAt { get; init; }

    /// <summary>
    /// 清理备注并限制其长度，使存入数据库的值总能放进标记块中。结果为空表示「无备注」。
    /// </summary>
    public static string NormalizeNote(string? note)
    {
        var trimmed = (note ?? string.Empty).Trim();

        return trimmed.Length <= MaxNoteLength ? trimmed : trimmed[..MaxNoteLength];
    }
}
