using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using FrameShelf.App.Models;

namespace FrameShelf.App.ViewModels;

/// <summary>
/// The left-bottom panel that manages the library tag dictionary. Tags can only be created here.
/// </summary>
public partial class TagManagerViewModel : ObservableObject
{
    private readonly MainViewModel _owner;

    /// <summary>Creates the tag manager for the given main view model.</summary>
    public TagManagerViewModel(MainViewModel owner)
    {
        _owner = owner ?? throw new ArgumentNullException(nameof(owner));
    }

    public ObservableCollection<Tag> Tags { get; } = [];

    [ObservableProperty]
    private string _newTagName = string.Empty;

    [ObservableProperty]
    private bool _hasTags;

    /// <summary>Replaces the tag list with the latest store contents.</summary>
    public void SetTags(IReadOnlyList<Tag> tags)
    {
        Tags.Clear();

        foreach (var tag in tags.OrderBy(tag => tag.Name, StringComparer.CurrentCultureIgnoreCase))
        {
            Tags.Add(tag);
        }

        HasTags = Tags.Count > 0;
    }

    /// <summary>Clears the list when the library closes.</summary>
    public void Reset()
    {
        Tags.Clear();
        NewTagName = string.Empty;
        HasTags = false;
    }

    [RelayCommand]
    private async Task AddTagAsync()
    {
        var store = _owner.Store;

        if (store is null)
        {
            return;
        }

        try
        {
            await store.CreateTagAsync(NewTagName);
            NewTagName = string.Empty;
            await _owner.RefreshTagsAsync();
            _owner.SetStatus("已添加标签。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"添加标签失败：{exception.Message}");
        }
    }

    [RelayCommand]
    private async Task RenameTagAsync(Tag? tag)
    {
        var store = _owner.Store;

        if (store is null || tag is null)
        {
            return;
        }

        var name = _owner.Dialogs.PromptText("重命名标签", "标签名称", tag.Name);

        if (name is null)
        {
            return;
        }

        if (string.Equals(name.Trim(), tag.Name, StringComparison.Ordinal))
        {
            return;
        }

        try
        {
            await store.RenameTagAsync(tag.Id, name);
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已将标签重命名为“{name.Trim()}”。");
        }
        catch (Exception exception) when (exception is ArgumentException
            or InvalidOperationException)
        {
            _owner.ShowErrorDialog(exception.Message);
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"重命名标签失败：{exception.Message}");
        }
    }

    [RelayCommand]
    private async Task DeleteTagAsync(Tag? tag)
    {
        var store = _owner.Store;

        if (store is null || tag is null)
        {
            return;
        }

        var message = tag.MediaCount > 0
            ? $"标签“{tag.Name}”正被 {tag.MediaCount} 个媒体使用，删除后这些媒体将不再带有该标签。确定删除吗？"
            : $"确定删除标签“{tag.Name}”吗？";

        if (!_owner.Dialogs.Confirm(message, "删除标签"))
        {
            return;
        }

        try
        {
            await store.DeleteTagAsync(tag.Id);
            await _owner.RefreshTagsAsync();
            _owner.SetStatus($"已删除标签“{tag.Name}”。");
        }
        catch (Exception exception)
        {
            _owner.ShowErrorDialog($"删除标签失败：{exception.Message}");
        }
    }
}
