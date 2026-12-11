using FrameShelf.App.Models;

namespace FrameShelf.App.Services;

/// <summary>
/// The input of a single step of the thumbnail pipeline.
/// </summary>
/// <param name="SourcePath">Absolute path of the media file the thumbnail is made from.</param>
/// <param name="DestinationPath">Absolute path of the file the generator has to write.</param>
/// <param name="Kind">Kind of the media file.</param>
/// <param name="FfmpegPath">Configured ffmpeg executable, or null when ffmpeg should be taken from the PATH.</param>
internal sealed record ThumbnailRequest(
    string SourcePath,
    string DestinationPath,
    MediaKind Kind,
    string? FfmpegPath);

/// <summary>
/// One step of the thumbnail pipeline. A generator writes a JPEG file to the destination path
/// and reports whether it succeeded; the service decides which generator runs next.
/// </summary>
internal interface IThumbnailGenerator
{
    /// <summary>
    /// Creates a thumbnail for <see cref="ThumbnailRequest.SourcePath"/> and writes it to
    /// <see cref="ThumbnailRequest.DestinationPath"/>. Returns false when no thumbnail could be produced.
    /// </summary>
    Task<bool> TryGenerateAsync(ThumbnailRequest request, CancellationToken cancellationToken);
}
