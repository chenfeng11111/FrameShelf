using FrameShelf.App.Models;
using FrameShelf.App.ViewModels;

namespace FrameShelf.App.Services;

/// <summary>新建资源库弹窗收集到的值。</summary>
public sealed record NewLibraryRequest(string FolderPath, string Name);

/// <summary>在移动弹窗中选择的目标文件夹；文件夹为 null 时表示资源库根目录。</summary>
public sealed record MoveToRequest(string? TargetFolder);

/// <summary>
/// 重复项窗口关闭后请求主窗口执行的动作：移除勾选的副本
/// （用户确认后它们会被移入回收站），或在浏览区中显示某个视频。
/// </summary>
public sealed record DuplicateDialogResult(IReadOnlyList<MediaRecord> Remove, MediaRecord? Reveal);

/// <summary>
/// 视图模型使用的窗口与弹窗交互。实现方负责创建 WPF 弹窗，
/// 因此视图模型永远不会直接引用窗口类型。
/// </summary>
public interface IDialogService
{
    /// <summary>显示文件夹选择框并返回所选文件夹，取消时返回 null。</summary>
    string? PickFolder(string title, string? initialDirectory = null);

    /// <summary>显示可多选的媒体文件选择框并返回所选文件。</summary>
    IReadOnlyList<string>? PickMediaFiles(string title = "选择媒体文件");

    /// <summary>显示可多选的文件夹选择框并返回所选文件夹。</summary>
    IReadOnlyList<string>? PickFolders(string title = "选择文件夹");

    /// <summary>请用户确认某个操作。</summary>
    bool Confirm(string message, string title = "FrameShelf");

    /// <summary>显示错误消息。</summary>
    void ShowError(string message, string title = "FrameShelf");

    /// <summary>请求输入单行文本；取消时返回 null。</summary>
    string? PromptText(string title, string label, string initialValue = "");

    /// <summary>请求输入应用的唯一一条评分备注；取消时返回 null。</summary>
    string? PromptRatingNote(string initialValue = "");

    /// <summary>显示用于创建资源库的弹窗；取消时返回 null。</summary>
    NewLibraryRequest? CreateLibrary(string? initialFolder = null);

    /// <summary>以模态方式显示导入弹窗。用户在启动导入后关闭该弹窗时返回 true。</summary>
    bool ShowImportDialog(ImportDialogViewModel viewModel);

    /// <summary>
    /// 以模态方式显示重复项窗口。返回用户所请求的结果 — 要移除的勾选副本，
    /// 或要显示的一个视频 — 若窗口在未执行任何操作的情况下关闭则返回 null。
    /// </summary>
    DuplicateDialogResult? ShowDuplicateVideosDialog(DuplicateVideosDialogViewModel viewModel);

    /// <summary>
    /// 显示资源库的文件夹选择器。<paramref name="folders"/> 是相对资源库的路径；
    /// <paramref name="initialFolder"/> 存在时会被预先选中。取消时返回 null。
    /// </summary>
    MoveToRequest? PickLibraryFolder(string title, IReadOnlyList<string> folders, string? initialFolder);

    /// <summary>
    /// 为选中的媒体显示「添加标签」选择框。<paramref name="libraryTags"/> 是标签字典，
    /// <paramref name="tagGroups"/> 是它的分组（仅用于组织列表）；
    /// <paramref name="assignedTagIds"/> 是每个选中项都已带有的标签，
    /// <paramref name="partiallyAssignedTagIds"/> 是仅部分选中项带有的标签，
    /// <paramref name="mediaCount"/> 是选中项数量。返回要添加的标签，
    /// 弹窗取消时返回 null。
    /// </summary>
    IReadOnlyList<Tag>? PickTagsToAdd(
        IReadOnlyList<Tag> libraryTags,
        IReadOnlyList<TagGroup> tagGroups,
        IReadOnlyCollection<long> assignedTagIds,
        IReadOnlyCollection<long> partiallyAssignedTagIds,
        int mediaCount);
}
