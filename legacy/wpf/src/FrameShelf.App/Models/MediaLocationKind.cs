namespace FrameShelf.App.Models;

/// <summary>
/// 媒体文件相对于其所属资源库的存放位置。
/// </summary>
public enum MediaLocationKind
{
    /// <summary>文件存放在资源库文件夹内；其路径相对于资源库根目录。</summary>
    Library = 0,

    /// <summary>文件保留在原位置；其路径为绝对路径。</summary>
    Referenced = 1
}
