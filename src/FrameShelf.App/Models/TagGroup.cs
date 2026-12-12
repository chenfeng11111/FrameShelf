namespace FrameShelf.App.Models;

/// <summary>
/// A group created in the tag manager. Groups only organize the tag dictionary so that tags are
/// easier to find when managing them or when adding them to media; grouping has no effect on
/// filtering or on the tags of a media item.
/// </summary>
public sealed record TagGroup(long Id, string Name);