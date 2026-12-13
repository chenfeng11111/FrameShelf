namespace FrameShelf.App.Models;

/// <summary>
/// 整个应用共用的唯一一条评分备注的规则。该备注是显示在星级旁边的自由文本，
/// 既不属于某个媒体项，也不属于某个资源库。
/// </summary>
public static class RatingNoteRules
{
    /// <summary>评分备注保留的最大长度；更长的输入在保存时会被截断。</summary>
    public const int MaxLength = 2000;

    /// <summary>
    /// 清理评分备注并限制其长度，使存入应用设置的值总能适配备注弹窗和工具提示。
    /// 结果为空表示「无备注」。
    /// </summary>
    public static string Normalize(string? note)
    {
        var trimmed = (note ?? string.Empty).Trim();

        return trimmed.Length <= MaxLength ? trimmed : trimmed[..MaxLength];
    }
}
