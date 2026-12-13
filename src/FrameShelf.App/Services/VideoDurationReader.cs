using System.IO;
using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// Reads the technical metadata of one video and stores it, so that its duration becomes known.
/// </summary>
/// <remarks>
/// <para>
/// Both the background duration index of the browser and the duplicate scan read durations while the
/// user waits, and both have to keep the same promises about the library database:
/// </para>
/// <list type="bullet">
/// <item><description>
/// a file that is read but yields nothing usable is stored with an empty metadata row, because that
/// row is the record of the attempt and stops the same broken file from being opened again;
/// </description></item>
/// <item><description>
/// a file that is missing for now is not written at all, so it is analysed once it is back.
/// </description></item>
/// </list>
/// </remarks>
internal static class VideoDurationReader
{
    /// <summary>Analyses one video and stores the result. Returns true when a duration was found.</summary>
    public static async Task<bool> EnsureMetadataAsync(
        MediaRecord record,
        Library library,
        ILibraryStore store,
        IMetadataService metadata,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(record);
        ArgumentNullException.ThrowIfNull(library);
        ArgumentNullException.ThrowIfNull(store);
        ArgumentNullException.ThrowIfNull(metadata);

        var path = record.ResolvePath(library.RootPath);

        if (!File.Exists(path))
        {
            return false;
        }

        MediaMetadata? result;

        try
        {
            result = await metadata
                .ExtractAsync(path, MediaKind.Video, cancellationToken)
                .ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception)
        {
            result = null;
        }

        await store
            .SaveMetadataAsync(
                record.Id,
                result ?? new MediaMetadata { ExtractedAt = DateTimeOffset.UtcNow },
                cancellationToken)
            .ConfigureAwait(false);

        return result?.Duration is { } duration && duration > TimeSpan.Zero;
    }
}
