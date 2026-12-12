using CommunityToolkit.Mvvm.ComponentModel;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// One section of the "add tags" dialog: a tag group, or the "未分组" section. Sections can be
/// collapsed, and searching opens them so that matches are not hidden behind a header.
/// </summary>
public partial class TagPickerGroupViewModel : ObservableObject
{
    /// <summary>Creates a section. A null <paramref name="id"/> is the "未分组" section.</summary>
    public TagPickerGroupViewModel(
        long? id,
        string name,
        bool showHeader,
        bool isExpanded,
        IReadOnlyList<TagPickerItemViewModel> items)
    {
        Id = id;
        Name = name ?? throw new ArgumentNullException(nameof(name));
        ShowHeader = showHeader;
        Items = items ?? throw new ArgumentNullException(nameof(items));
        _isExpanded = isExpanded;
    }

    public long? Id { get; }

    public string Name { get; }

    /// <summary>False only when the library has no groups at all, so the list stays flat.</summary>
    public bool ShowHeader { get; }

    public long Key => Id ?? TagGroupRules.UngroupedKey;

    public IReadOnlyList<TagPickerItemViewModel> Items { get; }

    public string HeaderText => $"{Name}（{Items.Count}）";

    [ObservableProperty]
    private bool _isExpanded;
}
