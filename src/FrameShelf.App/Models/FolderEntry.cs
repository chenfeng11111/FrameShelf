namespace FrameShelf.App.Models;

/// <summary>
/// Number of media items directly stored in one folder, used to build the folder tree.
/// </summary>
public sealed record FolderEntry(MediaLocationKind LocationKind, string Folder, int Count);
