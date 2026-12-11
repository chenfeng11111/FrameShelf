using CommunityToolkit.Mvvm.ComponentModel;

namespace FrameShelf.App.ViewModels;

/// <summary>One clickable star of the rating control.</summary>
public partial class StarViewModel : ObservableObject
{
    /// <summary>Creates a star for the given rating value (1 through 5).</summary>
    public StarViewModel(int value)
    {
        Value = value;
    }

    public int Value { get; }

    public string Glyph => IsFilled ? "★" : "☆";

    [ObservableProperty]
    private bool _isFilled;

    partial void OnIsFilledChanged(bool value) =>
        OnPropertyChanged(nameof(Glyph));
}
