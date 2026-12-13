using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// 详情面板中的一个标签块。当只有部分选中媒体项带有该标签时，该标签块即为部分状态；
/// 移除它会从所有选中项上移除该标签。
/// </summary>
public sealed class TagAssignmentViewModel
{
    /// <summary>为当前选中项的一个标签创建标签块。</summary>
    public TagAssignmentViewModel(Tag tag, bool isPartial)
    {
        Tag = tag ?? throw new ArgumentNullException(nameof(tag));
        IsPartial = isPartial;
    }

    public Tag Tag { get; }

    public long Id => Tag.Id;

    public string Name => Tag.Name;

    /// <summary>当只有部分选中媒体项带有该标签时为 true。</summary>
    public bool IsPartial { get; }

    /// <summary>标签块文本；部分分配会被标记，使批量编辑的结果可预期。</summary>
    public string DisplayName => IsPartial ? $"{Name}（部分）" : Name;

    public string ToolTip => IsPartial
        ? $"“{Name}”只在部分选中项上，点击 × 可从所有选中项移除"
        : $"“{Name}”，点击 × 可从所有选中项移除";
}