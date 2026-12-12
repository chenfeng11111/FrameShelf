using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>A folder order mode shown in the folder tree toolbar.</summary>
public sealed record FolderSortOption(FolderSortMode Mode, string Label)
{
    public override string ToString() => Label;
}
