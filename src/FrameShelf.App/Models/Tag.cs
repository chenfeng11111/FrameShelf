namespace FrameShelf.App.Models;

/// <summary>
/// A tag created in the tag manager, together with the number of media items carrying it and the
/// group it is listed under (<see langword="null"/> when it is not grouped).
/// </summary>
public sealed record Tag(long Id, string Name, int MediaCount, long? GroupId = null);