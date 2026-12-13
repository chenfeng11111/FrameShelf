using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 资源库的文件夹级组织：列出和创建文件夹，以及在文件夹之间移动资源库文件。
/// </summary>
public interface ILibraryOrganizer
{
    /// <summary>
    /// 以资源库相对路径的形式列出资源库文件夹内的每个文件夹，包括不含媒体的文件夹。
    /// 数据目录永远不会被包含在内。
    /// </summary>
    IReadOnlyList<string> GetFolders(Library library);

    /// <summary>
    /// 在 <paramref name="parentFolder"/> 下创建文件夹（为 null 或空表示资源库根目录），
    /// 并返回其资源库相对路径。
    /// </summary>
    Task<string> CreateFolderAsync(
        Library library,
        string? parentFolder,
        string name,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 重命名磁盘上的资源库文件夹，并改写其中媒体的存储路径，
    /// 包括其子文件夹中的媒体。<paramref name="newName"/> 是不含任何父级路径的新文件夹名。
    /// 返回新的资源库相对文件夹路径。资源库根目录和数据目录不能重命名，
    /// 若目标已存在则拒绝操作。
    /// </summary>
    Task<string> RenameFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        string newName,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 将资源库文件移动到 <paramref name="targetFolder"/>（为 null 或空表示资源库根目录）
    /// 并更新其记录。外部引用文件保持原样，计为已跳过。
    /// <paramref name="progress"/> 接收已处理的文件数，包括跳过和失败的文件，
    /// 这样一批数百个文件也能显示处理进度。
    /// </summary>
    Task<MoveResult> MoveMediaAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string? targetFolder,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 重命名磁盘上的资源库文件并更新其记录。<paramref name="newName"/> 是不含扩展名的文件名，
    /// 扩展名保持不变。返回新的资源库相对路径。
    /// 外部引用文件位于资源库之外，会被拒绝。
    /// </summary>
    Task<string> RenameMediaAsync(
        Library library,
        ILibraryStore store,
        MediaRecord record,
        string newName,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 用一个输入的名称重命名多个资源库文件，规则与 Windows 资源管理器的多选重命名一致：
    /// 每个文件按给定顺序编号为「name (1)」「name (2)」…，且各自保留原有扩展名；
    /// 若名称本身已以括号数字结尾，则从该数字继续编号。
    /// 文件夹中仍被占用的名称会被跳过。
    /// 外部引用文件位于资源库之外，计为已跳过；
    /// 磁盘上缺失的文件则记为失败。
    /// <paramref name="progress"/> 接收已处理的记录数，包括跳过和失败的记录。
    /// </summary>
    Task<BatchRenameResult> RenameMediaBatchAsync(
        Library library,
        ILibraryStore store,
        IReadOnlyList<MediaRecord> records,
        string newName,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 删除资源库文件夹及其内部的所有内容（文件和子文件夹），
    /// 并移除其中媒体的记录。外部引用文件永远不会被触碰。
    /// 已从磁盘上消失的文件夹也会从资源库中移除。
    /// 返回被移除的记录数。
    /// </summary>
    Task<int> DeleteFolderAsync(
        Library library,
        ILibraryStore store,
        string folder,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 删除 <paramref name="records"/> 的资源库文件（送入回收站），
    /// 以便移除这些记录。已从磁盘上消失的文件，
    /// 以及永远不会被触碰的外部引用文件，同样视为可移除；
    /// 文件存在但无法删除时记为失败，并保留其记录。
    /// <paramref name="progress"/> 接收目前已处理的记录数，包括失败的记录，
    /// 因为把大量选中项送入回收站时每个文件都要花一些时间。
    /// </summary>
    Task<MediaRemovalResult> DeleteMediaFilesAsync(
        Library library,
        IReadOnlyList<MediaRecord> records,
        IProgress<MediaOperationProgress>? progress = null,
        CancellationToken cancellationToken = default);
}
