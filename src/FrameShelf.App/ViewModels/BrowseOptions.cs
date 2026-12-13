using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>浏览区工具栏中显示的一个排序字段。</summary>
public sealed record SortOption(MediaSortField Field, string Label)
{
    public override string ToString() => Label;
}

/// <summary>浏览区工具栏中显示的一个评分筛选条件。</summary>
public sealed record RatingFilterOption(int Value, string Label)
{
    public override string ToString() => Label;
}

/// <summary>标签筛选如何组合多个已勾选的标签。</summary>
public sealed record TagMatchOption(TagMatchMode Mode, string Label)
{
    public override string ToString() => Label;
}
