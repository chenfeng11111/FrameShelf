namespace FrameShelf.App.Models;

/// <summary>Progress of a batch operation that walks a list of media files.</summary>
/// <param name="Total">Files the operation was asked to handle.</param>
/// <param name="Completed">Files handled so far, including skipped and failed ones.</param>
public readonly record struct MediaOperationProgress(int Total, int Completed);