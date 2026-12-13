using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Read and write access to the database of one open library. Implementations must be safe to call
/// from several threads (the UI thread and background import tasks).
/// </summary>
public interface ILibraryStore : IDisposable
{
    Library Library { get; }

    Task<IReadOnlyList<MediaRecord>> QueryMediaAsync(MediaQuery query, CancellationToken cancellationToken = default);

    Task<int> CountMediaAsync(MediaQuery query, CancellationToken cancellationToken = default);

    /// <summary>
    /// Returns up to <paramref name="limit"/> videos of <paramref name="scope"/> with an id greater
    /// than <paramref name="afterId"/> that were never analysed, so that their duration (and the rest
    /// of their technical metadata) can be read in the background. Iterating with the id of the last
    /// record keeps the walk going even when a file has to be left for later.
    /// </summary>
    Task<IReadOnlyList<MediaRecord>> QueryVideosWithoutMetadataAsync(
        MediaQuery scope,
        long afterId,
        int limit,
        CancellationToken cancellationToken = default);

    /// <summary>Returns the number of videos of <paramref name="scope"/> that were never analysed.</summary>
    Task<int> CountVideosWithoutMetadataAsync(MediaQuery scope, CancellationToken cancellationToken = default);

    /// <summary>
    /// Returns every video of <paramref name="scope"/> with the duration stored in
    /// <c>media_metadata</c> (0 when the video was never analysed or has no usable duration) and the
    /// resolution of that row, ordered by duration and then by file name. Used by the duplicate scan,
    /// which compares the durations of one folder.
    /// </summary>
    Task<IReadOnlyList<VideoDurationEntry>> QueryVideoDurationsAsync(
        MediaQuery scope,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Inserts the records and returns the ones actually inserted, with their ids.
    /// Records whose (location kind, stored path) already exists are skipped.
    /// </summary>
    Task<IReadOnlyList<MediaRecord>> AddMediaAsync(
        IReadOnlyList<MediaRecord> records,
        CancellationToken cancellationToken = default);

    Task RemoveMediaAsync(IReadOnlyList<long> mediaIds, CancellationToken cancellationToken = default);

    /// <summary>
    /// Deletes the records of every library file in <paramref name="folder"/> and in its subfolders
    /// and returns the ids of the deleted records. Referenced files are never touched.
    /// </summary>
    Task<IReadOnlyList<long>> RemoveMediaInFolderAsync(
        string folder,
        CancellationToken cancellationToken = default);

    /// <summary>Updates the recorded file size and last write time of a media item.</summary>
    Task UpdateFileStateAsync(
        long mediaId,
        long sizeBytes,
        DateTimeOffset lastWriteTime,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Updates the stored path and folder of a library file after it was moved inside the library.
    /// </summary>
    Task MoveMediaAsync(
        long mediaId,
        string storedPath,
        string folder,
        CancellationToken cancellationToken = default);

    /// <summary>Updates the stored path and file name of a library file after it was renamed in place.</summary>
    Task RenameMediaAsync(
        long mediaId,
        string storedPath,
        string fileName,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Rewrites the stored path and folder of every library file inside <paramref name="oldFolder"/>
    /// and its subfolders after the folder was renamed on disk. Returns the number of updated
    /// records; referenced files are never touched.
    /// </summary>
    Task<int> RenameFolderAsync(
        string oldFolder,
        string newFolder,
        CancellationToken cancellationToken = default);

    /// <summary>Returns the number of media items stored directly in each folder.</summary>
    Task<IReadOnlyList<FolderEntry>> GetFoldersAsync(CancellationToken cancellationToken = default);

    /// <summary>
    /// Returns the folder presentation settings of the library: the sort mode of the folder tree and
    /// the manual order of its top-level folders. A library that never recorded an order returns
    /// <see cref="FolderOrderState.Default"/>.
    /// </summary>
    Task<FolderOrderState> GetFolderOrderAsync(CancellationToken cancellationToken = default);

    /// <summary>Replaces the folder sort mode and the recorded manual order of the top-level folders.</summary>
    Task SaveFolderOrderAsync(FolderOrderState state, CancellationToken cancellationToken = default);

    /// <summary>Sets the rating (0-5) of the given media items.</summary>
    Task SetRatingAsync(IReadOnlyList<long> mediaIds, int rating, CancellationToken cancellationToken = default);

    /// <summary>Returns all tags with the number of media items carrying each of them.</summary>
    Task<IReadOnlyList<Tag>> GetTagsAsync(CancellationToken cancellationToken = default);

    /// <summary>Creates a tag. Throws <see cref="InvalidOperationException"/> when the name is already taken.</summary>
    Task<Tag> CreateTagAsync(string name, CancellationToken cancellationToken = default);

    /// <summary>
    /// Creates a tag inside <paramref name="groupId"/> (or ungrouped when it is null). Throws
    /// <see cref="InvalidOperationException"/> when the name is already taken or the group is gone.
    /// </summary>
    Task<Tag> CreateTagAsync(string name, long? groupId, CancellationToken cancellationToken = default);

    Task RenameTagAsync(long tagId, string name, CancellationToken cancellationToken = default);

    /// <summary>Deletes a tag and removes it from every media item.</summary>
    Task DeleteTagAsync(long tagId, CancellationToken cancellationToken = default);

    /// <summary>Returns all tag groups, used only to organize the tag dictionary.</summary>
    Task<IReadOnlyList<TagGroup>> GetTagGroupsAsync(CancellationToken cancellationToken = default);

    /// <summary>
    /// Creates a tag group. Throws <see cref="InvalidOperationException"/> when the name is already
    /// taken and <see cref="ArgumentException"/> when it is empty or too long.
    /// </summary>
    Task<TagGroup> CreateTagGroupAsync(string name, CancellationToken cancellationToken = default);

    Task RenameTagGroupAsync(long groupId, string name, CancellationToken cancellationToken = default);

    /// <summary>Deletes a group. Its tags are kept and become ungrouped.</summary>
    Task DeleteTagGroupAsync(long groupId, CancellationToken cancellationToken = default);

    /// <summary>Moves a tag into another group; a null group makes it ungrouped.</summary>
    Task SetTagGroupAsync(long tagId, long? groupId, CancellationToken cancellationToken = default);

    /// <summary>Returns the tags of every media item, keyed by media id.</summary>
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

    /// <summary>Returns the progress markers of a video, ordered by position.</summary>
    Task<IReadOnlyList<MediaMarker>> GetMarkersAsync(
        long mediaId,
        CancellationToken cancellationToken = default);

    /// <summary>
    /// Adds a progress marker for <paramref name="mediaId"/> and returns it with its database id.
    /// The note is trimmed and limited to <see cref="MediaMarker.MaxNoteLength"/> characters.
    /// </summary>
    Task<MediaMarker> AddMarkerAsync(
        long mediaId,
        long positionMs,
        string? note,
        CancellationToken cancellationToken = default);

    /// <summary>Replaces the note of a marker; an empty note keeps only the time point.</summary>
    Task UpdateMarkerNoteAsync(
        long markerId,
        string? note,
        CancellationToken cancellationToken = default);

    /// <summary>Deletes a single progress marker.</summary>
    Task RemoveMarkerAsync(long markerId, CancellationToken cancellationToken = default);
}
