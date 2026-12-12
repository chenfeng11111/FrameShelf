using System.Windows.Input;

namespace FrameShelf.App.ViewModels;

/// <summary>One "移到分组" entry of a tag in the tag manager; a null group means "未分组".</summary>
public sealed class TagMoveTargetViewModel
{
    /// <summary>Creates a move target for the given group.</summary>
    public TagMoveTargetViewModel(string name, long? groupId, ICommand command)
    {
        Name = name ?? throw new ArgumentNullException(nameof(name));
        GroupId = groupId;
        Command = command ?? throw new ArgumentNullException(nameof(command));
    }

    public string Name { get; }

    public long? GroupId { get; }

    public ICommand Command { get; }
}
