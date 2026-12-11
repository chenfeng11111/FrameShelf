using CommunityToolkit.Mvvm.ComponentModel;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>A check box in the detail panel's tag checklist.</summary>
public partial class TagCheckItemViewModel : ObservableObject
{
    private readonly Action<TagCheckItemViewModel> _onChanged;
    private bool _suppressNotification;

    /// <summary>Creates a check item with its initial tri-state value.</summary>
    public TagCheckItemViewModel(Tag tag, bool? initialState, Action<TagCheckItemViewModel> onChanged)
    {
        Tag = tag ?? throw new ArgumentNullException(nameof(tag));
        _onChanged = onChanged ?? throw new ArgumentNullException(nameof(onChanged));
        _isChecked = initialState;
    }

    public Tag Tag { get; }

    public string DisplayText => $"{Tag.Name}（{Tag.MediaCount}）";

    [ObservableProperty]
    private bool? _isChecked;

    /// <summary>Sets the tri-state value without invoking the change callback.</summary>
    public void SetState(bool? state)
    {
        _suppressNotification = true;

        try
        {
            IsChecked = state;
        }
        finally
        {
            _suppressNotification = false;
        }
    }

    partial void OnIsCheckedChanged(bool? value)
    {
        if (!_suppressNotification)
        {
            _onChanged(this);
        }
    }
}
