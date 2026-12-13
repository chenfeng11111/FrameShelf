using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>文件夹树工具栏中展示的一种文件夹排序模式。</summary>
public sealed record FolderSortOption(FolderSortMode Mode, string Label)
{
    public override string ToString() => Label;
}
