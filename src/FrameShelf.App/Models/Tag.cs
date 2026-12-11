namespace FrameShelf.App.Models;

/// <summary>
/// A tag created in the tag manager, together with the number of media items carrying it.
/// </summary>
public sealed record Tag(long Id, string Name, int MediaCount);
