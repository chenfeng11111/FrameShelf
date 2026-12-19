namespace FrameShelf.App.ViewModels;

/// <summary>一行媒体卡片；外层的虚拟化列表绑定到这些行。</summary>
public sealed class MediaRowViewModel
{
    /// <summary>创建一行，最多容纳 <c>ItemsPerRow</c> 张连续卡片。</summary>
    public MediaRowViewModel(IReadOnlyList<MediaItemViewModel> items)
    {
        Items = items ?? throw new ArgumentNullException(nameof(items));
    }

    /// <summary>本行显示的卡片。</summary>
    public IReadOnlyList<MediaItemViewModel> Items { get; }
}
