using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class NullServiceTests
{
    [Fact]
    public async Task NullThumbnailServiceAlwaysReturnsNull()
    {
        IThumbnailService service = new NullThumbnailService();
        var library = new Library(Path.GetTempPath(), "库");

        var result = await service.GetThumbnailAsync(
            library,
            new MediaRecord
            {
                LocationKind = MediaLocationKind.Library,
                StoredPath = "a.jpg",
                Folder = string.Empty,
                FileName = "a.jpg"
            });

        Assert.Null(result);
    }

    [Fact]
    public async Task NullMetadataServiceAlwaysReturnsNull()
    {
        IMetadataService service = new NullMetadataService();

        var result = await service.ExtractAsync("a.jpg", MediaKind.Image);

        Assert.Null(result);
    }
}
