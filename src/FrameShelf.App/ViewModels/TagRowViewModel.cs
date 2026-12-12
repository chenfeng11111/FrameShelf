using System.Windows.Input;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One tag row of the tag manager. Rows are rebuilt whenever the tag list changes, so rename, delete
/// and "移到分组" are plain commands created for this row by the manager.
/// </summary>
public sealed class TagRowViewModel
{
    /// <summary>Creates a row for a library tag.</summary>
    public TagRowViewModel(Tag tag)
    {
        Tag = tag ?? throw new ArgumentNullException(nameof(tag));
    }

    public Tag Tag { get; }

    public long Id => Tag.Id;

    public string Name => Tag.Name;

    public int MediaCount => Tag.MediaCount;

    public long? GroupId => Tag.GroupId;

    /// <summary>Groups the tag can be moved to; empty when there is nowhere to move it.</summary>
    public IReadOnlyList<TagMoveTargetViewModel> MoveTargets { get; set; } = [];

    public bool HasMoveTargets => MoveTargets.Count > 0;

    public ICommand? RenameCommand { get; set; }

    public ICommand? DeleteCommand { get; set; }
}
