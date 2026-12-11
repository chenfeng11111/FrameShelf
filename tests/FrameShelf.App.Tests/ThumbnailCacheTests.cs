using System.IO;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class ThumbnailCacheTests
{
    [Fact]
    public async Task TrimDeletesTheLeastRecentlyUsedThumbnailsFirst()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        var oldest = CreateEntry(workspace, "1.jpg", 100, hoursAgo: 3);
        var middle = CreateEntry(workspace, "2.jpg", 100, hoursAgo: 2);
        var newest = CreateEntry(workspace, "3.jpg", 100, hoursAgo: 1);

        var deleted = await cache.TrimAsync(workspace.Path, limitBytes: 150);

        Assert.Equal(2, deleted);
        Assert.False(File.Exists(oldest));
        Assert.False(File.Exists(middle));
        Assert.True(File.Exists(newest));
    }

    [Fact]
    public async Task TrimKeepsTheCacheWhenItFitsTheLimit()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        CreateEntry(workspace, "1.jpg", 100, hoursAgo: 2);
        CreateEntry(workspace, "2.jpg", 100, hoursAgo: 1);

        var deleted = await cache.TrimAsync(workspace.Path, limitBytes: 200);

        Assert.Equal(0, deleted);
        Assert.Equal(2, CountThumbnails(workspace));
    }

    [Fact]
    public async Task TrimLeavesRoomBelowTheLimitForNewThumbnails()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        CreateEntry(workspace, "1.jpg", 100, hoursAgo: 4);
        CreateEntry(workspace, "2.jpg", 100, hoursAgo: 3);
        CreateEntry(workspace, "3.jpg", 100, hoursAgo: 2);
        CreateEntry(workspace, "4.jpg", 100, hoursAgo: 1);

        // One entry is removed although the cache would already fit exactly into the limit.
        var deleted = await cache.TrimAsync(workspace.Path, limitBytes: 350);

        Assert.Equal(1, deleted);
        Assert.Equal(300, cache.GetSize(workspace.Path));
        Assert.True(cache.GetSize(workspace.Path) <= 350L * 9 / 10);
    }

    [Fact]
    public async Task TouchedThumbnailIsKeptLongerThanAnUnusedOne()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        var used = CreateEntry(workspace, "1.jpg", 100, hoursAgo: 3);
        var unused = CreateEntry(workspace, "2.jpg", 100, hoursAgo: 2);

        cache.Touch(used);

        var deleted = await cache.TrimAsync(workspace.Path, limitBytes: 150);

        Assert.Equal(1, deleted);
        Assert.True(File.Exists(used));
        Assert.False(File.Exists(unused));
    }

    [Fact]
    public void TouchRefreshesTheAccessTime()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();
        var thumbnail = CreateEntry(workspace, "1.jpg", 100, hoursAgo: 5);

        cache.Touch(thumbnail);

        Assert.True(DateTime.UtcNow - File.GetLastAccessTimeUtc(thumbnail) < TimeSpan.FromMinutes(1));
    }

    [Fact]
    public async Task FilesThatAreNotThumbnailsAreIgnored()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        var thumbnail = CreateEntry(workspace, "1.jpg", 100, hoursAgo: 2);
        var leftover = CreateEntry(workspace, "1.abcd.tmp", 1024, hoursAgo: 3);

        var deleted = await cache.TrimAsync(workspace.Path, limitBytes: 50);

        Assert.Equal(1, deleted);
        Assert.False(File.Exists(thumbnail));
        Assert.True(File.Exists(leftover));
    }

    [Fact]
    public async Task MissingCacheDirectoryIsTreatedAsEmpty()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();
        var missing = workspace.Combine("thumbnails", "missing");

        Assert.Equal(0, cache.GetSize(missing));
        Assert.Equal(0, await cache.TrimAsync(missing, limitBytes: 100));
        Assert.Equal(0, await cache.EnforceLimitAsync(missing, limitBytes: 100));
    }

    [Fact]
    public async Task TrackedWritesAreCountedWithoutListingTheDirectoryAgain()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        // The empty cache is remembered first, so the check below relies on the tracked size.
        Assert.Equal(0, cache.GetSize(workspace.Path));

        var thumbnail = CreateEntry(workspace, "1.jpg", 100, hoursAgo: 1);
        cache.Track(workspace.Path, 100);

        Assert.Equal(1, await cache.EnforceLimitAsync(workspace.Path, limitBytes: 50));
        Assert.False(File.Exists(thumbnail));
    }

    [Fact]
    public async Task NoLimitMeansNothingIsDeleted()
    {
        using var workspace = new TempDirectory();
        var cache = new ThumbnailCache();

        CreateEntry(workspace, "1.jpg", 100, hoursAgo: 2);

        Assert.Equal(0, await cache.EnforceLimitAsync(workspace.Path, limitBytes: 0));
        Assert.Equal(1, CountThumbnails(workspace));
    }

    private static string CreateEntry(TempDirectory workspace, string name, int length, double hoursAgo)
    {
        var path = workspace.Combine(name);
        File.WriteAllBytes(path, new byte[length]);
        File.SetLastAccessTimeUtc(path, DateTime.UtcNow.AddHours(-hoursAgo));

        return path;
    }

    private static int CountThumbnails(TempDirectory workspace) =>
        Directory.GetFiles(workspace.Path, "*.jpg").Length;
}
