namespace FrameShelf.App.ViewModels;

/// <summary>One choice of the "添加到" group picker in the tag manager.</summary>
public sealed class TagGroupOptionViewModel
{
    /// <summary>Creates an option; a null id is the "未分组" choice.</summary>
    public TagGroupOptionViewModel(long? id, string name)
    {
        Id = id;
        Name = name ?? throw new ArgumentNullException(nameof(name));
    }

    public long? Id { get; }

    public string Name { get; }
}
