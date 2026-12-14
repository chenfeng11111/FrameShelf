using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;

namespace FrameShelf.App.Tests;

public sealed class AppSettingsServiceTests
{
    [Fact]
    public void MissingFileLoadsDefaults()
    {
        using var workspace = new TempDirectory();
        var service = new AppSettingsService(workspace.Combine("settings.json"));
        var beforeLoad = service.Current;

        service.Load();

        Assert.Same(beforeLoad, service.Current);
        Assert.Equal(1320, service.Current.WindowWidth);
        Assert.Equal(840, service.Current.WindowHeight);
        Assert.Equal(ColumnRatios.DefaultLeft, service.Current.LeftColumnRatio);
        Assert.Equal(ColumnRatios.DefaultRight, service.Current.RightColumnRatio);
        Assert.Equal(AppSettings.DefaultDuplicatePreviewRatio, service.Current.DuplicatePreviewRatio);
        Assert.Equal(DuplicateScanOptions.DefaultToleranceMs, service.Current.DuplicateToleranceMs);
        Assert.Equal(BrowseZoom.DefaultItemsPerRow, service.Current.ItemsPerRow);
        Assert.Equal(PlaybackRates.Normal, service.Current.PlaybackRate);
        Assert.Equal(AppSettings.DefaultThumbnailCacheLimitBytes, service.Current.ThumbnailCacheLimitBytes);
        Assert.Empty(service.Current.RecentLibraries);
    }

    [Fact]
    public void SaveThenLoadRoundTripsValues()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("config", "settings.json");

        var first = new AppSettingsService(path);
        first.Load();
        first.Current.WindowWidth = 1500;
        first.Current.WindowHeight = 900;
        first.Current.WindowMaximized = true;
        first.Current.LeftColumnRatio = 0.25;
        first.Current.RightColumnRatio = 0.3;
        first.Current.DuplicatePreviewRatio = 0.4;
        first.Current.DuplicateToleranceMs = 500;
        first.Current.LeftTopRatio = 0.7;
        first.Current.RightTopRatio = 0.4;
        first.Current.ItemsPerRow = 8;
        first.Current.PlaybackRate = 1.5;
        first.Current.FfmpegPath = @"C:\tools\ffmpeg.exe";
        first.Current.ThumbnailCacheLimitBytes = 512L * 1024 * 1024;
        first.AddRecentLibrary(new Library(workspace.Combine("库一"), "库一"));

        first.Save();

        var second = new AppSettingsService(path);
        second.Load();

        Assert.Equal(1500, second.Current.WindowWidth);
        Assert.Equal(900, second.Current.WindowHeight);
        Assert.True(second.Current.WindowMaximized);
        Assert.Equal(0.25, second.Current.LeftColumnRatio);
        Assert.Equal(0.3, second.Current.RightColumnRatio);
        Assert.Equal(0.4, second.Current.DuplicatePreviewRatio);
        Assert.Equal(500, second.Current.DuplicateToleranceMs);
        Assert.Equal(0.7, second.Current.LeftTopRatio);
        Assert.Equal(0.4, second.Current.RightTopRatio);
        Assert.Equal(8, second.Current.ItemsPerRow);
        Assert.Equal(1.5, second.Current.PlaybackRate);
        Assert.Equal(@"C:\tools\ffmpeg.exe", second.Current.FfmpegPath);
        Assert.Equal(512L * 1024 * 1024, second.Current.ThumbnailCacheLimitBytes);

        var recent = Assert.Single(second.Current.RecentLibraries);
        Assert.Equal("库一", recent.Name);
        Assert.Equal(Path.GetFullPath(workspace.Combine("库一")), recent.Path);
    }

    [Fact]
    public void RatingNoteRoundTripsAndIsTrimmed()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");

        var first = new AppSettingsService(path);
        first.Load();
        first.Current.RatingNote = "  用来记录值得收藏的片子  ";
        first.Save();

        var second = new AppSettingsService(path);
        second.Load();

        Assert.Equal("用来记录值得收藏的片子", second.Current.RatingNote);
    }

    [Fact]
    public void OverlongRatingNoteIsTruncatedWhenLoaded()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        var note = new string('评', RatingNoteRules.MaxLength + 10);
        File.WriteAllText(path, System.Text.Json.JsonSerializer.Serialize(new { ratingNote = note }));

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(RatingNoteRules.MaxLength, service.Current.RatingNote.Length);
    }

    [Fact]
    public void MissingRatingNoteLoadsAsEmpty()
    {
        using var workspace = new TempDirectory();
        var service = new AppSettingsService(workspace.Combine("settings.json"));

        service.Load();

        Assert.Equal(string.Empty, service.Current.RatingNote);
    }

    [Fact]
    public void CorruptFileIsMovedAsideAndDefaultsAreUsed()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, "{ definitely not json");

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(1320, service.Current.WindowWidth);
        Assert.Empty(service.Current.RecentLibraries);
        Assert.False(File.Exists(path));
        Assert.True(File.Exists(path + ".bad"));
    }

    [Fact]
    public void LoadedValuesAreClampedAndSanitized()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, """
            {
              "windowWidth": 100,
              "windowHeight": 100,
              "windowLeft": 12.5,
              "windowTop": null,
              "windowMaximized": false,
              "leftColumnRatio": 0.001,
              "rightColumnRatio": 2,
              "leftTopRatio": 0.01,
              "rightTopRatio": 2,
              "itemsPerRow": 99,
              "playbackRate": 1.9,
              "ffmpegPath": "",
              "thumbnailCacheLimitBytes": -5,
              "recentLibraries": [
                { "path": "C:\\Library", "name": "Library", "lastOpened": "2024-01-01T00:00:00+00:00" },
                { "path": "", "name": "ignored", "lastOpened": "2024-01-01T00:00:00+00:00" }
              ]
            }
            """);

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(800, service.Current.WindowWidth);
        Assert.Equal(500, service.Current.WindowHeight);
        Assert.Equal(12.5, service.Current.WindowLeft);
        Assert.Null(service.Current.WindowTop);
        Assert.Equal(ColumnRatios.MinSide, service.Current.LeftColumnRatio);
        Assert.Equal(ColumnRatios.MaxSide, service.Current.RightColumnRatio);
        Assert.Equal(0.15, service.Current.LeftTopRatio);
        Assert.Equal(0.85, service.Current.RightTopRatio);
        Assert.Equal(BrowseZoom.MaxItemsPerRow, service.Current.ItemsPerRow);
        Assert.Equal(2.0, service.Current.PlaybackRate);
        Assert.Null(service.Current.FfmpegPath);
        Assert.Equal(AppSettings.DefaultThumbnailCacheLimitBytes, service.Current.ThumbnailCacheLimitBytes);

        var recent = Assert.Single(service.Current.RecentLibraries);
        Assert.Equal(@"C:\Library", recent.Path);
    }

    [Fact]
    public void LegacyPixelColumnWidthsAreMigratedToShares()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, """
            {
              "windowWidth": 1320,
              "windowHeight": 840,
              "leftColumnWidth": 300,
              "rightColumnWidth": 420
            }
            """);

        var service = new AppSettingsService(path);
        service.Load();

        // 三列共同分配窗口宽度减去两个 5 px 分隔条后的空间。
        Assert.Equal(300d / 1310d, service.Current.LeftColumnRatio, 6);
        Assert.Equal(420d / 1310d, service.Current.RightColumnRatio, 6);
        Assert.Null(service.Current.LeftColumnWidth);
        Assert.Null(service.Current.RightColumnWidth);

        service.Save();

        var json = File.ReadAllText(path);
        Assert.DoesNotContain("leftColumnWidth", json);
        Assert.DoesNotContain("rightColumnWidth", json);
        Assert.Contains("leftColumnRatio", json);
    }

    [Theory]
    [InlineData("5", 0.75)]
    [InlineData("-1", 0.15)]
    [InlineData("0.4", 0.4)]
    public void DuplicatePreviewRatioIsClamped(string stored, double expected)
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, $$"""{ "duplicatePreviewRatio": {{stored}} }""");

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(expected, service.Current.DuplicatePreviewRatio, 6);
    }

    [Theory]
    [InlineData("0", 0)]
    [InlineData("200", 200)]
    [InlineData("300", 200)]
    [InlineData("500", 500)]
    [InlineData("2000", 1000)]
    [InlineData("60000", 1000)]
    public void DuplicateToleranceIsSnappedToOfferedOptions(string stored, long expected)
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, $$"""{ "duplicateToleranceMs": {{stored}} }""");

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(expected, service.Current.DuplicateToleranceMs);
    }

    [Fact]
    public void ColumnsThatWouldCollapseTheMiddleAreScaledDown()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, """{ "leftColumnRatio": 0.6, "rightColumnRatio": 0.6 }""");

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(1 - ColumnRatios.MinMiddle, service.Current.LeftColumnRatio + service.Current.RightColumnRatio, 6);
        Assert.Equal(service.Current.LeftColumnRatio, service.Current.RightColumnRatio, 6);
    }

    [Fact]
    public void ThumbnailCacheLimitOfZeroIsKeptAsUnlimited()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, """{ "thumbnailCacheLimitBytes": 0 }""");

        var service = new AppSettingsService(path);
        service.Load();

        Assert.Equal(0, service.Current.ThumbnailCacheLimitBytes);
    }

    [Fact]
    public void DialogSizesRoundTrip()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");

        var first = new AppSettingsService(path);
        first.Load();
        first.Current.DialogSizes["duplicateVideos"] = new WindowSize { Width = 1440, Height = 960 };
        first.Current.DialogSizes["moveTo"] = new WindowSize { Width = 520, Height = 600 };

        first.Save();

        var second = new AppSettingsService(path);
        second.Load();

        Assert.Equal(2, second.Current.DialogSizes.Count);
        Assert.Equal(1440, second.Current.DialogSizes["duplicateVideos"].Width);
        Assert.Equal(960, second.Current.DialogSizes["duplicateVideos"].Height);
        Assert.Equal(520, second.Current.DialogSizes["moveTo"].Width);
        Assert.Equal(600, second.Current.DialogSizes["moveTo"].Height);
    }

    [Fact]
    public void UnusableDialogSizesAreDropped()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");
        File.WriteAllText(path, """
            {
              "dialogSizes": {
                "duplicateVideos": { "width": 1440, "height": 960 },
                "": { "width": 700, "height": 500 },
                "  ": { "width": 700, "height": 500 },
                "zeroWidth": { "width": 0, "height": 900 },
                "zeroHeight": { "width": 1360, "height": 0 },
                "negative": { "width": -1360, "height": 900 },
                "absurd": { "width": 1000000000, "height": 900 }
              }
            }
            """);

        var service = new AppSettingsService(path);
        service.Load();

        var size = Assert.Single(service.Current.DialogSizes);
        Assert.True(service.Current.DialogSizes.ContainsKey("duplicateVideos"));
        Assert.Equal(1440, size.Value.Width);
        Assert.Equal(960, size.Value.Height);
    }

    [Fact]
    public void DialogSizesAreKeyedWithoutCase()
    {
        using var workspace = new TempDirectory();
        var path = workspace.Combine("settings.json");

        var first = new AppSettingsService(path);
        first.Load();
        first.Current.DialogSizes["duplicateVideos"] = new WindowSize { Width = 1440, Height = 960 };
        first.Save();

        var second = new AppSettingsService(path);
        second.Load();

        Assert.True(second.Current.DialogSizes.ContainsKey("duplicatevideos"));
        Assert.Equal(1440, second.Current.DialogSizes["DUPLICATEVIDEOS"].Width);
    }

    [Fact]
    public void RecentLibrariesAreOrderedDeduplicatedAndLimited()
    {
        using var workspace = new TempDirectory();
        var service = new AppSettingsService(workspace.Combine("settings.json"));
        service.Load();

        for (var index = 1; index <= 12; index++)
        {
            service.AddRecentLibrary(new Library(workspace.Combine($"库{index}"), $"库{index}"));
        }

        Assert.Equal(10, service.Current.RecentLibraries.Count);
        Assert.Equal(Path.GetFullPath(workspace.Combine("库12")), service.Current.RecentLibraries[0].Path);
        Assert.Equal(Path.GetFullPath(workspace.Combine("库3")), service.Current.RecentLibraries[^1].Path);

        service.AddRecentLibrary(new Library(workspace.Combine("库5"), "库5"));

        Assert.Equal(10, service.Current.RecentLibraries.Count);
        Assert.Equal(Path.GetFullPath(workspace.Combine("库5")), service.Current.RecentLibraries[0].Path);
        Assert.Equal(
            1,
            service.Current.RecentLibraries.Count(entry =>
                string.Equals(entry.Path, Path.GetFullPath(workspace.Combine("库5")), StringComparison.OrdinalIgnoreCase)));

        service.RemoveRecentLibrary(Path.GetFullPath(workspace.Combine("库5")).ToUpperInvariant());

        Assert.DoesNotContain(service.Current.RecentLibraries, entry =>
            string.Equals(entry.Path, Path.GetFullPath(workspace.Combine("库5")), StringComparison.OrdinalIgnoreCase));
        Assert.Equal(9, service.Current.RecentLibraries.Count);
    }

    [Fact]
    public void RecentLibraryUsesLibraryRootPathAndCurrentInstanceIsStable()
    {
        using var workspace = new TempDirectory();
        var service = new AppSettingsService(workspace.Combine("settings.json"));
        service.Load();

        var current = service.Current;
        var library = new Library(workspace.Combine("库"), "库");

        service.AddRecentLibrary(library);

        Assert.Same(current, service.Current);
        Assert.Equal(library.RootPath, service.Current.RecentLibraries[0].Path);
        Assert.NotEqual(default, service.Current.RecentLibraries[0].LastOpened);
    }
}
