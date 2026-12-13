using System.Windows.Input;

namespace FrameShelf.App.ViewModels;

/// <summary>标签管理器中某个标签的一个「移到分组」条目；分组为 null 表示「未分组」。</summary>
public sealed class TagMoveTargetViewModel
{
    /// <summary>为指定分组创建移动目标。</summary>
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
