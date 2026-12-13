namespace FrameShelf.App.Models;

/// <summary>
/// 直接存放在某个文件夹中的媒体项数量，用于构建文件夹树。
/// </summary>
public sealed record FolderEntry(MediaLocationKind LocationKind, string Folder, int Count);
