using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One tag chip in the detail panel. A chip is partial when only some of the selected media items
/// carry the tag; removing it removes the tag from every selected item.
/// </summary>
public sealed class TagAssignmentViewModel
{
    /// <summary>Creates a chip for a tag of the current selection.</summary>
    public TagAssignmentViewModel(Tag tag, bool isPartial)
    {
        Tag = tag ?? throw new ArgumentNullException(nameof(tag));
        IsPartial = isPartial;
    }

    public Tag Tag { get; }

    public long Id => Tag.Id;

    public string Name => Tag.Name;

    /// <summary>True when only some of the selected media items carry the tag.</summary>
    public bool IsPartial { get; }

    /// <summary>Chip text; partial assignments are marked so batch edits are predictable.</summary>
    public string DisplayName => IsPartial ? $"{Name}（部分）" : Name;

    public string ToolTip => IsPartial
        ? $"“{Name}”只在部分选中项上，点击 × 可从所有选中项移除"
        : $"“{Name}”，点击 × 可从所有选中项移除";
}