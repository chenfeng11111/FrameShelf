using System.Windows.Input;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 标签管理器中的一行标签。只要标签列表发生变化，这些行就会被重建，
/// 因此重命名、删除和「移到分组」都是管理器为这一行单独创建的简单命令。
/// </summary>
public sealed class TagRowViewModel
{
    /// <summary>为某个资源库标签创建一行。</summary>
    public TagRowViewModel(Tag tag)
    {
        Tag = tag ?? throw new ArgumentNullException(nameof(tag));
    }

    public Tag Tag { get; }

    public long Id => Tag.Id;

    public string Name => Tag.Name;

    public int MediaCount => Tag.MediaCount;

    public long? GroupId => Tag.GroupId;

    /// <summary>标签可以移动到的分组；没有可移动的目标时为空。</summary>
    public IReadOnlyList<TagMoveTargetViewModel> MoveTargets { get; set; } = [];

    public bool HasMoveTargets => MoveTargets.Count > 0;

    public ICommand? RenameCommand { get; set; }

    public ICommand? DeleteCommand { get; set; }
}
