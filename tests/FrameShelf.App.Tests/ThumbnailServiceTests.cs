using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using SkiaSharp;

namespace FrameShelf.App.Tests;

public sealed class ThumbnailServiceTests
{
    [Fact]
    public async Task FreshCacheEntryIsReturnedWithoutCallingAGenerator()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(11, "a.jpg");
        var mediaPath = CreateMediaFile(library, record);

        File.SetLastWriteTimeUtc(mediaPath, DateTime.UtcNow.AddMinutes(-5));

        var thumbnailPath = Path.Combine(library.ThumbnailDirectory, "11.jpg");
        Directory.CreateDirectory(library.ThumbnailDirectory);
        File.WriteAllBytes(thumbnailPath, CreateJpegBytes());

        var generator = new StubGenerator();
        var service = CreateService(generator);

        var result = await service.GetThumbnailAsync(library, record);

        Assert.Equal(thumbnailPath, result);
        Assert.Equal(0, generator.CallCount);
    }

    [Fact]
    public async Task StaleCacheEntryIsRegeneratedAfterTheMediaFileChanged()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(12, "a.jpg");
        var mediaPath = CreateMediaFile(library, record);

        var thumbnailPath = Path.Combine(library.ThumbnailDirectory, "12.jpg");
        Directory.CreateDirectory(library.ThumbnailDirectory);
        File.WriteAllBytes(thumbnailPath, CreateJpegBytes());

        File.SetLastWriteTimeUtc(thumbnailPath, DateTime.UtcNow.AddMinutes(-10));

        // The media file was changed after the thumbnail was made.
        File.SetLastWriteTimeUtc(mediaPath, DateTime.UtcNow.AddMinutes(-1));

        var generator = new StubGenerator();
        var service = CreateService(generator);

        var result = await service.GetThumbnailAsync(library, record);

        Assert.Equal(1, generator.CallCount);
        Assert.Equal(thumbnailPath, result);
        Assert.True(File.Exists(thumbnailPath));
    }

    [Fact]
    public async Task GeneratedThumbnailIsAValidJpeg()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(13, "a.jpg");
        CreateMediaFile(library, record);

        var generator = new StubGenerator();
        var service = CreateService(generator);

        var result = await service.GetThumbnailAsync(library, record);

        Assert.NotNull(result);
        Assert.Equal(Path.Combine(library.ThumbnailDirectory, "13.jpg"), result);

        var bytes = await File.ReadAllBytesAsync(result);

        Assert.True(bytes.Length > 4);
        Assert.Equal(0xFF, bytes[0]);
        Assert.Equal(0xD8, bytes[1]);

        using var bitmap = SKBitmap.Decode(result);

        Assert.NotNull(bitmap);
        Assert.True(bitmap.Width > 0);
        Assert.True(bitmap.Height > 0);
    }

    [Fact]
    public async Task CacheLimitDeletesTheLeastRecentlyUsedThumbnails()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        Directory.CreateDirectory(library.ThumbnailDirectory);

        foreach (var (name, hoursAgo) in new[] { ("1.jpg", 3), ("2.jpg", 2), ("3.jpg", 1) })
        {
            var cached = Path.Combine(library.ThumbnailDirectory, name);
            File.WriteAllBytes(cached, new byte[100]);
            File.SetLastAccessTimeUtc(cached, DateTime.UtcNow.AddHours(-hoursAgo));
        }

        var record = CreateRecord(4, "a.jpg");
        CreateMediaFile(library, record);

        var settings = new FakeSettings();
        settings.Current.ThumbnailCacheLimitBytes = 250;

        var generator = new StubGenerator { PayloadSize = 100 };
        var service = new ThumbnailService(settings, generator, generator, generator);

        var result = await service.GetThumbnailAsync(library, record);

        // 400 cached bytes crossed the 250 byte limit: the two oldest entries are deleted while the
        // thumbnail that was just generated and the more recently used one stay.
        Assert.NotNull(result);
        Assert.True(File.Exists(result));
        Assert.False(File.Exists(Path.Combine(library.ThumbnailDirectory, "1.jpg")));
        Assert.False(File.Exists(Path.Combine(library.ThumbnailDirectory, "2.jpg")));
        Assert.True(File.Exists(Path.Combine(library.ThumbnailDirectory, "3.jpg")));
    }

    [Fact]
    public async Task ExistingCacheIsTrimmedWhenTheLibraryIsOpened()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        Directory.CreateDirectory(library.ThumbnailDirectory);

        foreach (var (name, hoursAgo) in new[] { ("1.jpg", 3), ("2.jpg", 2) })
        {
            var cached = Path.Combine(library.ThumbnailDirectory, name);
            File.WriteAllBytes(cached, new byte[100]);
            File.SetLastAccessTimeUtc(cached, DateTime.UtcNow.AddHours(-hoursAgo));
        }

        var settings = new FakeSettings();
        settings.Current.ThumbnailCacheLimitBytes = 150;

        var generator = new StubGenerator();
        var service = new ThumbnailService(settings, generator, generator, generator);

        await service.EnsureCacheWithinLimitAsync(library);

        Assert.False(File.Exists(Path.Combine(library.ThumbnailDirectory, "1.jpg")));
        Assert.True(File.Exists(Path.Combine(library.ThumbnailDirectory, "2.jpg")));
        Assert.Equal(0, generator.CallCount);
    }

    [Fact]
    public async Task CacheLimitOfZeroKeepsEveryThumbnail()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        Directory.CreateDirectory(library.ThumbnailDirectory);

        var cached = Path.Combine(library.ThumbnailDirectory, "1.jpg");
        File.WriteAllBytes(cached, new byte[100]);

        var record = CreateRecord(2, "a.jpg");
        CreateMediaFile(library, record);

        var settings = new FakeSettings();
        settings.Current.ThumbnailCacheLimitBytes = 0;

        var generator = new StubGenerator { PayloadSize = 100 };
        var service = new ThumbnailService(settings, generator, generator, generator);

        var result = await service.GetThumbnailAsync(library, record);

        Assert.NotNull(result);
        Assert.True(File.Exists(result));
        Assert.True(File.Exists(cached));
    }

    [Fact]
    public async Task FailingGeneratorReturnsNullAndLeavesNoTemporaryFiles()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(14, "a.jpg");
        CreateMediaFile(library, record);

        var shell = new StubGenerator { Succeeds = false };
        var fallback = new StubGenerator { Succeeds = false };
        var service = CreateService(shell, fallback, fallback);

        var result = await service.GetThumbnailAsync(library, record);

        Assert.Null(result);

        // The Shell is asked first, the fallback generator runs afterwards.
        Assert.Equal(1, shell.CallCount);
        Assert.Equal(1, fallback.CallCount);
        Assert.Empty(Directory.GetFiles(library.ThumbnailDirectory, "*.tmp"));
        Assert.Empty(Directory.GetFiles(library.ThumbnailDirectory));
    }

    [Fact]
    public async Task MissingMediaFileReturnsNull()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(15, "missing.jpg");

        var generator = new StubGenerator();
        var service = CreateService(generator);

        var result = await service.GetThumbnailAsync(library, record);

        Assert.Null(result);
        Assert.Equal(0, generator.CallCount);
    }

    [Fact]
    public async Task ConcurrentRequestsForTheSameRecordGenerateOnlyOneThumbnail()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(16, "a.jpg");
        CreateMediaFile(library, record);

        var generator = new StubGenerator { Delay = TimeSpan.FromMilliseconds(300) };
        var service = CreateService(generator);

        var results = await Task.WhenAll(
            service.GetThumbnailAsync(library, record),
            service.GetThumbnailAsync(library, record),
            service.GetThumbnailAsync(library, record));

        Assert.Equal(1, generator.CallCount);
        Assert.All(results, result => Assert.Equal(Path.Combine(library.ThumbnailDirectory, "16.jpg"), result));
    }

    [Fact]
    public async Task RealServiceTurnsAPngIntoAJpeg()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(17, "image.png");
        var mediaPath = library.ResolvePath(record);

        CreatePngFile(mediaPath, 640, 480);

        var service = new ThumbnailService(new FakeSettings());

        var result = await service.GetThumbnailAsync(library, record);

        Assert.NotNull(result);
        Assert.Equal(Path.Combine(library.ThumbnailDirectory, "17.jpg"), result);

        var bytes = await File.ReadAllBytesAsync(result);

        Assert.Equal(0xFF, bytes[0]);
        Assert.Equal(0xD8, bytes[1]);

        using var bitmap = SKBitmap.Decode(result);

        Assert.NotNull(bitmap);
        Assert.True(bitmap.Width > 0);
        Assert.True(bitmap.Height > 0);
        Assert.True(bitmap.Width <= 480);
        Assert.True(bitmap.Height <= 480);
    }

    [Fact]
    public async Task CancelledRequestPropagatesTheCancellation()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        var record = CreateRecord(18, "a.jpg");
        CreateMediaFile(library, record);

        var generator = new StubGenerator { Delay = TimeSpan.FromSeconds(30) };
        var service = CreateService(generator);

        using var cancellation = new CancellationTokenSource();
        var pending = service.GetThumbnailAsync(library, record, cancellation.Token);

        cancellation.Cancel();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => pending);
    }

    private static ThumbnailService CreateService(StubGenerator generator) =>
        CreateService(generator, generator, generator);

    private static ThumbnailService CreateService(
        StubGenerator shell,
        StubGenerator video,
        StubGenerator image) =>
        new(new FakeSettings(), shell, video, image);

    private static MediaRecord CreateRecord(long id, string fileName, MediaKind kind = MediaKind.Image) => new()
    {
        Id = id,
        LocationKind = MediaLocationKind.Library,
        StoredPath = fileName,
        Folder = string.Empty,
        FileName = fileName,
        Kind = kind,
        SizeBytes = 1,
        LastWriteTime = DateTimeOffset.UtcNow,
        ImportedAt = DateTimeOffset.UtcNow,
        Rating = 0
    };

    private static string CreateMediaFile(Library library, MediaRecord record)
    {
        var path = library.ResolvePath(record);

        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        File.WriteAllBytes(path, CreateJpegBytes());

        return path;
    }

    private static byte[] CreateJpegBytes()
    {
        using var bitmap = new SKBitmap(new SKImageInfo(16, 12, SKColorType.Rgb888x, SKAlphaType.Opaque));
        bitmap.Erase(SKColors.CornflowerBlue);

        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(SKEncodedImageFormat.Jpeg, 85);

        return data.ToArray();
    }

    private static void CreatePngFile(string path, int width, int height)
    {
        using var bitmap = new SKBitmap(new SKImageInfo(width, height, SKColorType.Rgb888x, SKAlphaType.Opaque));
        bitmap.Erase(SKColors.DarkOrange);

        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(SKEncodedImageFormat.Png, 100);

        using var stream = File.Create(path);
        data.SaveTo(stream);
    }

    private sealed class StubGenerator : IThumbnailGenerator
    {
        private int _calls;

        public int CallCount => Volatile.Read(ref _calls);

        public bool Succeeds { get; set; } = true;

        public TimeSpan Delay { get; set; }

        /// <summary>Size of the thumbnails written by the stub; a valid JPEG is written when unset.</summary>
        public int? PayloadSize { get; set; }

        public Task<bool> TryGenerateAsync(ThumbnailRequest request, CancellationToken cancellationToken)
        {
            Interlocked.Increment(ref _calls);

            if (!Succeeds)
            {
                return Task.FromResult(false);
            }

            return WriteAsync(request, cancellationToken);
        }

        private async Task<bool> WriteAsync(ThumbnailRequest request, CancellationToken cancellationToken)
        {
            if (Delay > TimeSpan.Zero)
            {
                await Task.Delay(Delay, cancellationToken);
            }

            var bytes = PayloadSize is { } size ? new byte[size] : CreateJpegBytes();

            await File.WriteAllBytesAsync(request.DestinationPath, bytes, cancellationToken);

            return true;
        }
    }

    private sealed class FakeSettings : IAppSettingsService
    {
        public AppSettings Current { get; } = new();

        public void Load()
        {
        }

        public void Save()
        {
        }

        public void AddRecentLibrary(Library library)
        {
        }

        public void RemoveRecentLibrary(string rootPath)
        {
        }
    }
}
