using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// 对一个已打开资源库数据库的读写访问。实现必须保证可从多个线程
/// 安全调用（UI 线程和后台导入任务）。
/// </summary>
public interface ILibraryStore : IDisposable
{
    Library Library { get; }

    Task<IReadOnlyList<MediaRecord>> QueryMediaAsync(MediaQuery query, CancellationToken cancellationToken = default);

    Task<int> CountMediaAsync(MediaQuery query, CancellationToken cancellationToken = default);

    /// <summary>
    /// 返回 <paramref name="scope"/> 中最多 <paramref name="limit"/> 个 id 大于
    /// <paramref name="afterId"/> 且从未分析过的视频，以便在后台读取其时长
    /// （以及其余技术元数据）。用最后一条记录的 id 继续迭代，
    /// 即使某个文件必须留到以后再处理，遍历也能继续推进。
    /// </summary>
    Task<IReadOnlyList<MediaRecord>> QueryVideosWithoutMetadataAsync(
        MediaQuery scope,
        long afterId,
        int limit,
        CancellationToken cancellationToken = default);

    /// <summary>返回 <paramref name="scope"/> 中从未分析过的视频数量。</summary>
    Task<int> CountVideosWithoutMetadataAsync(MediaQuery scope, CancellationToken cancellationToken = default);

    /// <summary>
    /// 返回 <paramref name="scope"/> 中的每个视频，附带存储在 <c>media_metadata</c> 中的时长
    /// （视频从未分析过或没有可用时长时为 0）以及该行的分辨率，
    /// 按时长排序，再按文件名排序。
    /// 供查重使用，用于比较同一文件夹内的时长。
    /// </summary>
    Task<IReadOnlyList<VideoDurationEntry>> QueryVideoDurationsAsync(
        MediaQuery scope,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 插入记录，并返回实际插入的记录及其 id。
    /// 若某记录的（位置类型、存储路径）已存在，则该记录会被跳过。
    /// </summary>
    Task<IReadOnlyList<MediaRecord>> AddMediaAsync(
        IReadOnlyList<MediaRecord> records,
        CancellationToken cancellationToken = default);

    Task RemoveMediaAsync(IReadOnlyList<long> mediaIds, CancellationToken cancellationToken = default);

    /// <summary>
    /// 删除 <paramref name="folder"/> 及其子文件夹中每个资源库文件的记录，
    /// 并返回被删除记录的 id。外部引用文件永远不会被触碰。
    /// </summary>
    Task<IReadOnlyList<long>> RemoveMediaInFolderAsync(
        string folder,
        CancellationToken cancellationToken = default);

    /// <summary>更新某个媒体项已记录的文件大小和最后写入时间。</summary>
    Task UpdateFileStateAsync(
        long mediaId,
        long sizeBytes,
        DateTimeOffset lastWriteTime,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 资源库文件在资源库内部被移动后，更新其存储路径和文件夹。
    /// </summary>
    Task MoveMediaAsync(
        long mediaId,
        string storedPath,
        string folder,
        CancellationToken cancellationToken = default);

    /// <summary>资源库文件就地重命名后，更新其存储路径和文件名。</summary>
    Task RenameMediaAsync(
        long mediaId,
        string storedPath,
        string fileName,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 文件夹在磁盘上重命名后，改写 <paramref name="oldFolder"/> 及其子文件夹中
    /// 每个资源库文件的存储路径和文件夹。返回更新的记录数；
    /// 外部引用文件永远不会被触碰。
    /// </summary>
    Task<int> RenameFolderAsync(
        string oldFolder,
        string newFolder,
        CancellationToken cancellationToken = default);

    /// <summary>返回直接存储在每个文件夹中的媒体项数量。</summary>
    Task<IReadOnlyList<FolderEntry>> GetFoldersAsync(CancellationToken cancellationToken = default);

    /// <summary>
    /// 返回资源库的文件夹呈现设置：文件夹树的排序模式，
    /// 以及其顶层文件夹的手动顺序。从未记录过顺序的资源库返回
    /// <see cref="FolderOrderState.Default"/>。
    /// </summary>
    Task<FolderOrderState> GetFolderOrderAsync(CancellationToken cancellationToken = default);

    /// <summary>替换文件夹排序模式和已记录的顶层文件夹手动顺序。</summary>
    Task SaveFolderOrderAsync(FolderOrderState state, CancellationToken cancellationToken = default);

    /// <summary>设置给定媒体项的评分（0-5）。</summary>
    Task SetRatingAsync(IReadOnlyList<long> mediaIds, int rating, CancellationToken cancellationToken = default);

    /// <summary>返回所有标签，以及携带每个标签的媒体项数量。</summary>
    Task<IReadOnlyList<Tag>> GetTagsAsync(CancellationToken cancellationToken = default);

    /// <summary>创建标签。当名称已被占用时抛出 <see cref="InvalidOperationException"/>。</summary>
    Task<Tag> CreateTagAsync(string name, CancellationToken cancellationToken = default);

    /// <summary>
    /// 在 <paramref name="groupId"/> 内创建标签（为 null 时不分组）。当名称已被占用
    /// 或分组已不存在时抛出 <see cref="InvalidOperationException"/>。
    /// </summary>
    Task<Tag> CreateTagAsync(string name, long? groupId, CancellationToken cancellationToken = default);

    Task RenameTagAsync(long tagId, string name, CancellationToken cancellationToken = default);

    /// <summary>删除标签，并将其从所有媒体项中移除。</summary>
    Task DeleteTagAsync(long tagId, CancellationToken cancellationToken = default);

    /// <summary>返回所有标签分组，仅用于组织标签字典。</summary>
    Task<IReadOnlyList<TagGroup>> GetTagGroupsAsync(CancellationToken cancellationToken = default);

    /// <summary>
    /// 创建标签分组。名称已被占用时抛出 <see cref="InvalidOperationException"/>，
    /// 名称为空或过长时抛出 <see cref="ArgumentException"/>。
    /// </summary>
    Task<TagGroup> CreateTagGroupAsync(string name, CancellationToken cancellationToken = default);

    Task RenameTagGroupAsync(long groupId, string name, CancellationToken cancellationToken = default);

    /// <summary>删除分组。其中的标签会保留并变为未分组。</summary>
    Task DeleteTagGroupAsync(long groupId, CancellationToken cancellationToken = default);

    /// <summary>将标签移动到另一个分组；分组为 null 时变为未分组。</summary>
    Task SetTagGroupAsync(long tagId, long? groupId, CancellationToken cancellationToken = default);

    /// <summary>返回每个媒体项的标签，以媒体 id 为键。</summary>
    Task<IReadOnlyDictionary<long, IReadOnlyList<Tag>>> GetAllMediaTagsAsync(
        CancellationToken cancellationToken = default);

    Task AddTagToMediaAsync(
        IReadOnlyList<long> mediaIds,
        long tagId,
        CancellationToken cancellationToken = default);

    Task RemoveTagFromMediaAsync(
        IReadOnlyList<long> mediaIds,
        long tagId,
        CancellationToken cancellationToken = default);

    Task<MediaMetadata?> GetMetadataAsync(long mediaId, CancellationToken cancellationToken = default);

    Task SaveMetadataAsync(long mediaId, MediaMetadata metadata, CancellationToken cancellationToken = default);

    /// <summary>返回某个视频的进度标记，按位置排序。</summary>
    Task<IReadOnlyList<MediaMarker>> GetMarkersAsync(
        long mediaId,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// 为 <paramref name="mediaId"/> 添加进度标记，并返回带数据库 id 的该标记。
    /// 备注会被裁剪，且长度限制为 <see cref="MediaMarker.MaxNoteLength"/> 个字符。
    /// </summary>
    Task<MediaMarker> AddMarkerAsync(
        long mediaId,
        long positionMs,
        string? note,
        CancellationToken cancellationToken = default);

    /// <summary>替换标记的备注；备注为空时只保留时间点。</summary>
    Task UpdateMarkerNoteAsync(
        long markerId,
        string? note,
        CancellationToken cancellationToken = default);

    /// <summary>删除单个进度标记。</summary>
    Task RemoveMarkerAsync(long markerId, CancellationToken cancellationToken = default);
}
