using CommunityToolkit.Mvvm.ComponentModel;

namespace FrameShelf.App.ViewModels;

/// <summary>评分控件中一颗可点击的星。</summary>
public partial class StarViewModel : ObservableObject
{
    /// <summary>为指定评分值（1 到 5）创建一颗星。</summary>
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
