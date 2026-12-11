using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>A sort field shown in the browser toolbar.</summary>
public sealed record SortOption(MediaSortField Field, string Label)
{
    public override string ToString() => Label;
}

/// <summary>A rating filter shown in the browser toolbar.</summary>
public sealed record RatingFilterOption(int Value, string Label)
{
    public override string ToString() => Label;
}

/// <summary>How several checked tags are combined by the tag filter.</summary>
public sealed record TagMatchOption(TagMatchMode Mode, string Label)
{
    public override string ToString() => Label;
}
