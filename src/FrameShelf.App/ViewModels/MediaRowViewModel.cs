namespace FrameShelf.App.ViewModels;

/// <summary>A row of media cards; the outer virtualized list is bound to these rows.</summary>
public sealed class MediaRowViewModel
{
    /// <summary>Creates a row that holds up to <c>ItemsPerRow</c> consecutive cards.</summary>
    public MediaRowViewModel(IReadOnlyList<MediaItemViewModel> items)
    {
        Items = items ?? throw new ArgumentNullException(nameof(items));
    }

    /// <summary>Cards shown in this row.</summary>
    public IReadOnlyList<MediaItemViewModel> Items { get; }
}
