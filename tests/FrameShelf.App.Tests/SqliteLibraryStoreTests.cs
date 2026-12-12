using System.IO;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using Microsoft.Data.Sqlite;

namespace FrameShelf.App.Tests;

public sealed class SqliteLibraryStoreTests
{
    [Fact]
    public async Task InitializeIsIdempotentAndCreatesSchema()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.InitializeAsync();
        await store.InitializeAsync();

        Assert.True(File.Exists(library.DatabasePath));
        Assert.Equal(0, await store.CountMediaAsync(new MediaQuery()));
    }

    [Fact]
    public async Task InitializeRejectsNewerSchemaVersion()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        using (var store = await TestLibrary.OpenStoreAsync(library))
        {
            Assert.Equal(0, await store.CountMediaAsync(new MediaQuery()));
        }

        await using (var connection = new SqliteConnection(
            new SqliteConnectionStringBuilder
            {
                DataSource = library.DatabasePath,
                Pooling = false
            }.ToString()))
        {
            await connection.OpenAsync();
            using var command = connection.CreateCommand();
            command.CommandText = "UPDATE library_info SET value = '2' WHERE key = 'schema_version';";
            await command.ExecuteNonQueryAsync();
        }

        using var reopened = new SqliteLibraryStore(library);

        var exception = await Assert.ThrowsAsync<InvalidOperationException>(
            () => reopened.InitializeAsync());

        Assert.Equal("该资源库由更新版本的 FrameShelf 创建，无法打开。", exception.Message);
    }

    [Fact]
    public async Task AddMediaReturnsIdsAndSkipsDuplicates()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var first = TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg");
        var second = TestRecords.Library(Path.Combine("旅行", "b.mp4"), "b.mp4", kind: MediaKind.Video);

        var inserted = await store.AddMediaAsync([first, second]);

        Assert.Equal(2, inserted.Count);
        Assert.All(inserted, record => Assert.True(record.Id > 0));
        Assert.NotEqual(inserted[0].Id, inserted[1].Id);
        Assert.NotEqual(default, inserted[0].ImportedAt);

        var duplicate = await store.AddMediaAsync([first, second]);
        Assert.Empty(duplicate);
        Assert.Equal(2, await store.CountMediaAsync(new MediaQuery()));
    }

    [Fact]
    public async Task AddMediaDefaultsImportedAtToUtcNow()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var before = DateTimeOffset.UtcNow;
        var record = new MediaRecord
        {
            LocationKind = MediaLocationKind.Library,
            StoredPath = "a.jpg",
            Folder = string.Empty,
            FileName = "a.jpg",
            Kind = MediaKind.Image,
            SizeBytes = 1,
            LastWriteTime = new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
            ImportedAt = default,
            Rating = 0
        };
        var inserted = await store.AddMediaAsync([record]);
        var after = DateTimeOffset.UtcNow;

        Assert.InRange(inserted[0].ImportedAt, before, after);
    }

    [Fact]
    public async Task FolderFilterDoesNotMatchSiblingWithSharedPrefix()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library("root.jpg", "root.jpg"),
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg")
        ]);

        var exact = await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library,
            Folder = "旅行",
            IncludeSubfolders = false
        });

        Assert.Equal([Path.Combine("旅行", "a.jpg")], exact.Select(record => record.StoredPath));

        var withSubfolders = await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library,
            Folder = "旅行",
            IncludeSubfolders = true
        });

        Assert.Equal(
            [Path.Combine("旅行", "a.jpg"), Path.Combine("旅行", "2024", "b.jpg")],
            withSubfolders.Select(record => record.StoredPath));

        var rootWithSubfolders = await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library,
            Folder = string.Empty,
            IncludeSubfolders = true
        });

        Assert.Equal(4, rootWithSubfolders.Count);
    }

    [Fact]
    public async Task LocationKindFilterSeparatesLibraryAndReferencedMedia()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var externalPath = Path.Combine(workspace.Path, "外部", "x.jpg");

        await store.AddMediaAsync(
        [
            TestRecords.Library("inside.jpg", "inside.jpg"),
            TestRecords.Referenced(externalPath)
        ]);

        var libraryOnly = await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Library
        });
        var referencedOnly = await store.QueryMediaAsync(new MediaQuery
        {
            LocationKind = MediaLocationKind.Referenced
        });

        Assert.Single(libraryOnly);
        Assert.Equal("inside.jpg", libraryOnly[0].StoredPath);
        Assert.Single(referencedOnly);
        Assert.Equal(externalPath, referencedOnly[0].StoredPath);
    }

    [Fact]
    public async Task RatingFiltersWorkTogether()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.jpg", "b.jpg"),
            TestRecords.Library("c.jpg", "c.jpg")
        ]);

        await store.SetRatingAsync([inserted[0].Id], 0);
        await store.SetRatingAsync([inserted[1].Id], 3);
        await store.SetRatingAsync([inserted[2].Id], 5);

        var unrated = await store.QueryMediaAsync(new MediaQuery { UnratedOnly = true });
        var fourAndUp = await store.QueryMediaAsync(new MediaQuery { MinRating = 4 });
        var ratedOnly = await store.QueryMediaAsync(new MediaQuery { MinRating = 3 });

        Assert.Equal(["a.jpg"], unrated.Select(record => record.FileName));
        Assert.Equal(["c.jpg"], fourAndUp.Select(record => record.FileName));
        Assert.Equal(["b.jpg", "c.jpg"], ratedOnly.Select(record => record.FileName).Order());
    }

    [Fact]
    public async Task TagFiltersSupportAllAndAny()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.jpg", "b.jpg"),
            TestRecords.Library("c.jpg", "c.jpg")
        ]);

        var tagA = await store.CreateTagAsync("A");
        var tagB = await store.CreateTagAsync("B");
        var tagC = await store.CreateTagAsync("C");

        await store.AddTagToMediaAsync([inserted[0].Id], tagA.Id);
        await store.AddTagToMediaAsync([inserted[0].Id], tagB.Id);
        await store.AddTagToMediaAsync([inserted[1].Id], tagA.Id);
        await store.AddTagToMediaAsync([inserted[2].Id], tagC.Id);

        var all = await store.QueryMediaAsync(new MediaQuery
        {
            TagIds = [tagA.Id, tagB.Id],
            TagMatch = TagMatchMode.All
        });
        var any = await store.QueryMediaAsync(new MediaQuery
        {
            TagIds = [tagB.Id, tagC.Id],
            TagMatch = TagMatchMode.Any
        });

        Assert.Equal(["a.jpg"], all.Select(record => record.FileName));
        Assert.Equal(["a.jpg", "c.jpg"], any.Select(record => record.FileName).Order());
    }

    [Fact]
    public async Task SearchTreatsPercentAndUnderscoreAsLiterals()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library("100%.jpg", "100%.jpg"),
            TestRecords.Library("1000.jpg", "1000.jpg"),
            TestRecords.Library("a_b.jpg", "a_b.jpg"),
            TestRecords.Library("axb.jpg", "axb.jpg")
        ]);

        var percent = await store.QueryMediaAsync(new MediaQuery { SearchText = "%" });
        var underscore = await store.QueryMediaAsync(new MediaQuery { SearchText = "_" });
        var number = await store.QueryMediaAsync(new MediaQuery { SearchText = "100" });

        Assert.Equal(["100%.jpg"], percent.Select(record => record.FileName));
        Assert.Equal(["a_b.jpg"], underscore.Select(record => record.FileName));
        Assert.Equal(["100%.jpg", "1000.jpg"], number.Select(record => record.FileName).Order());
    }

    [Fact]
    public async Task EverySortFieldAndDirectionIsSupported()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var a = TestRecords.Library(
            "a.jpg", "a.jpg", 100,
            new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
            new DateTimeOffset(2024, 1, 3, 0, 0, 0, TimeSpan.Zero),
            5);
        var b = TestRecords.Library(
            "b.jpg", "b.jpg", 300,
            new DateTimeOffset(2024, 3, 1, 0, 0, 0, TimeSpan.Zero),
            new DateTimeOffset(2024, 1, 2, 0, 0, 0, TimeSpan.Zero),
            2);
        var c = TestRecords.Library(
            "c.jpg", "c.jpg", 200,
            new DateTimeOffset(2024, 2, 1, 0, 0, 0, TimeSpan.Zero),
            new DateTimeOffset(2024, 1, 1, 0, 0, 0, TimeSpan.Zero),
            0);

        await store.AddMediaAsync([b, a, c]);

        Assert.Equal(["a.jpg", "b.jpg", "c.jpg"], await NamesAsync(MediaSortField.FileName, SortDirection.Ascending));
        Assert.Equal(["c.jpg", "b.jpg", "a.jpg"], await NamesAsync(MediaSortField.FileName, SortDirection.Descending));
        Assert.Equal(["a.jpg", "c.jpg", "b.jpg"], await NamesAsync(MediaSortField.Size, SortDirection.Ascending));
        Assert.Equal(["b.jpg", "c.jpg", "a.jpg"], await NamesAsync(MediaSortField.Size, SortDirection.Descending));
        Assert.Equal(["a.jpg", "c.jpg", "b.jpg"], await NamesAsync(MediaSortField.LastWriteTime, SortDirection.Ascending));
        Assert.Equal(["b.jpg", "c.jpg", "a.jpg"], await NamesAsync(MediaSortField.LastWriteTime, SortDirection.Descending));
        Assert.Equal(["c.jpg", "b.jpg", "a.jpg"], await NamesAsync(MediaSortField.Rating, SortDirection.Ascending));
        Assert.Equal(["a.jpg", "b.jpg", "c.jpg"], await NamesAsync(MediaSortField.Rating, SortDirection.Descending));
        Assert.Equal(["c.jpg", "b.jpg", "a.jpg"], await NamesAsync(MediaSortField.ImportedAt, SortDirection.Ascending));
        Assert.Equal(["a.jpg", "b.jpg", "c.jpg"], await NamesAsync(MediaSortField.ImportedAt, SortDirection.Descending));

        async Task<string[]> NamesAsync(MediaSortField field, SortDirection direction)
        {
            var records = await store.QueryMediaAsync(new MediaQuery
            {
                SortField = field,
                SortDirection = direction
            });

            return records.Select(record => record.FileName).ToArray();
        }
    }

    [Fact]
    public async Task RandomSortRepeatsTheOrderOfTheSameSeedAndMovesForAnotherSeed()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
            Enumerable.Range(1, 40)
                .Select(index => TestRecords.Library($"file{index:D2}.jpg", $"file{index:D2}.jpg"))
                .ToList());

        var first = await NamesAsync(seed: 7);
        var second = await NamesAsync(seed: 7);
        var other = await NamesAsync(seed: 8);

        // The same seed has to reproduce the order exactly: a reload that was not asked for as a
        // new shuffle must not move the cards around.
        Assert.Equal(first, second);
        Assert.NotEqual(first, other);
        Assert.Equal(first.Order(), other.Order());
        Assert.NotEqual(Enumerable.Range(1, 40).Select(index => $"file{index:D2}.jpg"), first);

        // Reversing a shuffle would still be a shuffle, so the direction is not part of the query.
        var descending = await store.QueryMediaAsync(new MediaQuery
        {
            SortField = MediaSortField.Random,
            SortDirection = SortDirection.Descending,
            RandomSeed = 7
        });

        Assert.Equal(first, descending.Select(record => record.FileName));

        async Task<string[]> NamesAsync(int seed)
        {
            var records = await store.QueryMediaAsync(new MediaQuery
            {
                SortField = MediaSortField.Random,
                RandomSeed = seed
            });

            return records.Select(record => record.FileName).ToArray();
        }
    }

    [Fact]
    public async Task DurationSortTreatsNonVideoFilesAsZero()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var image = TestRecords.Library("a.jpg", "a.jpg");
        var shortVideo = TestRecords.Library("b.mp4", "b.mp4", kind: MediaKind.Video);
        var longVideo = TestRecords.Library("c.mp4", "c.mp4", kind: MediaKind.Video);
        var pendingVideo = TestRecords.Library("d.mp4", "d.mp4", kind: MediaKind.Video);

        var inserted = await store.AddMediaAsync([longVideo, image, shortVideo, pendingVideo]);
        var ids = inserted.ToDictionary(record => record.FileName, record => record.Id);

        // The image is given a duration as well: the kind decides that it counts as zero.
        await store.SaveMetadataAsync(
            ids["a.jpg"],
            new MediaMetadata { Duration = TimeSpan.FromSeconds(90) });
        await store.SaveMetadataAsync(
            ids["b.mp4"],
            new MediaMetadata { Duration = TimeSpan.FromSeconds(5) });
        await store.SaveMetadataAsync(
            ids["c.mp4"],
            new MediaMetadata { Duration = TimeSpan.FromSeconds(30) });

        // The video with no metadata yet counts as zero too, and equal durations fall back to
        // the file name in both directions.
        Assert.Equal(["a.jpg", "d.mp4", "b.mp4", "c.mp4"], await NamesAsync(SortDirection.Ascending));
        Assert.Equal(["c.mp4", "b.mp4", "a.jpg", "d.mp4"], await NamesAsync(SortDirection.Descending));

        async Task<string[]> NamesAsync(SortDirection direction)
        {
            var records = await store.QueryMediaAsync(new MediaQuery
            {
                SortField = MediaSortField.Duration,
                SortDirection = direction
            });

            return records.Select(record => record.FileName).ToArray();
        }
    }

    [Fact]
    public async Task RenameChangesTheStoredPathAndFileName()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
            [TestRecords.Library(Path.Combine("照片", "a.jpg"), "a.jpg")]);

        await store.RenameMediaAsync(
            inserted[0].Id,
            Path.Combine("照片", "b.jpg"),
            "b.jpg");

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(Path.Combine("照片", "b.jpg"), record.StoredPath);
        Assert.Equal("b.jpg", record.FileName);
        Assert.Equal("照片", record.Folder);
    }

    [Fact]
    public async Task RenameFolderRewritesThePathsOfTheFolderAndItsSubfolders()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var referencedPath = Path.Combine(workspace.Path, "外部", "ref.jpg");

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg"),
            TestRecords.Library("d.jpg", "d.jpg"),
            TestRecords.Referenced(referencedPath)
        ]);

        var updated = await store.RenameFolderAsync("旅行", "相册");

        Assert.Equal(2, updated);

        var records = await store.QueryMediaAsync(new MediaQuery());

        Assert.Equal(
            Path.Combine("相册", "a.jpg"),
            records.Single(record => record.FileName == "a.jpg").StoredPath);
        Assert.Equal(
            Path.Combine("相册", "2024", "b.jpg"),
            records.Single(record => record.FileName == "b.jpg").StoredPath);
        Assert.Equal(
            Path.Combine("相册", "2024"),
            records.Single(record => record.FileName == "b.jpg").Folder);

        // Folders that merely share a prefix, root files and referenced files stay unchanged.
        Assert.Equal(
            Path.Combine("旅行2", "c.jpg"),
            records.Single(record => record.FileName == "c.jpg").StoredPath);
        Assert.Equal("d.jpg", records.Single(record => record.FileName == "d.jpg").StoredPath);
        Assert.Equal(
            referencedPath,
            records.Single(record => record.LocationKind == MediaLocationKind.Referenced).StoredPath);
    }

    [Fact]
    public async Task RenameFolderTreatsLikeWildcardsInTheFolderNameAsLiterals()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("100%_a", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("1000xa", "b.jpg"), "b.jpg")
        ]);

        var updated = await store.RenameFolderAsync("100%_a", "已满");

        Assert.Equal(1, updated);

        var records = await store.QueryMediaAsync(new MediaQuery());

        Assert.Equal("已满", records.Single(record => record.FileName == "a.jpg").Folder);
        Assert.Equal(
            Path.Combine("1000xa", "b.jpg"),
            records.Single(record => record.FileName == "b.jpg").StoredPath);
    }

    [Fact]
    public async Task RenameFolderCanRenameANestedSubfolder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("旅行", "2024", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2025", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行", "c.jpg"), "c.jpg")
        ]);

        var updated = await store.RenameFolderAsync(Path.Combine("旅行", "2024"), Path.Combine("旅行", "存档"));

        Assert.Equal(1, updated);

        var records = await store.QueryMediaAsync(new MediaQuery());

        Assert.Equal(
            Path.Combine("旅行", "存档", "a.jpg"),
            records.Single(record => record.FileName == "a.jpg").StoredPath);
        Assert.Equal(
            Path.Combine("旅行", "2025", "b.jpg"),
            records.Single(record => record.FileName == "b.jpg").StoredPath);
        Assert.Equal(
            Path.Combine("旅行", "c.jpg"),
            records.Single(record => record.FileName == "c.jpg").StoredPath);
    }

    [Fact]
    public async Task SettingRatingOutsideRangeThrows()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);
        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);

        await Assert.ThrowsAsync<ArgumentOutOfRangeException>(
            () => store.SetRatingAsync([inserted[0].Id], 6));
        await Assert.ThrowsAsync<ArgumentOutOfRangeException>(
            () => store.SetRatingAsync([inserted[0].Id], -1));
    }

    [Fact]
    public async Task RemoveMediaCascadesTagsAndMetadata()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);
        var tag = await store.CreateTagAsync("风景");

        await store.AddTagToMediaAsync([inserted[0].Id], tag.Id);
        await store.SaveMetadataAsync(inserted[0].Id, new MediaMetadata { Width = 100, Height = 50 });

        await store.RemoveMediaAsync([inserted[0].Id]);

        Assert.Empty(await store.QueryMediaAsync(new MediaQuery()));
        Assert.Null(await store.GetMetadataAsync(inserted[0].Id));
        Assert.Empty(await store.GetAllMediaTagsAsync());

        var tags = await store.GetTagsAsync();
        Assert.Single(tags);
        Assert.Equal(0, tags[0].MediaCount);
    }

    [Fact]
    public async Task RemoveMediaInFolderDeletesTheFolderAndItsSubfoldersOnly()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var referencedPath = workspace.Combine("外部", "ref.jpg");
        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("root.jpg", "root.jpg"),
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "2024", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("旅行2", "c.jpg"), "c.jpg"),
            TestRecords.Referenced(referencedPath)
        ]);

        var removedIds = await store.RemoveMediaInFolderAsync("旅行");

        Assert.Equal([inserted[1].Id, inserted[2].Id], removedIds.Order());

        var remaining = await store.QueryMediaAsync(new MediaQuery());
        Assert.Equal(
            new[] { "root.jpg", Path.Combine("旅行2", "c.jpg"), referencedPath }
                .OrderBy(path => path, StringComparer.Ordinal),
            remaining.Select(record => record.StoredPath).OrderBy(path => path, StringComparer.Ordinal));
    }

    [Fact]
    public async Task RemoveMediaInFolderTreatsWildcardCharactersLiterally()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("100%_a", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("100%_ab", "b.jpg"), "b.jpg"),
            TestRecords.Library(Path.Combine("100%_a", "子", "c.jpg"), "c.jpg")
        ]);

        var removedIds = await store.RemoveMediaInFolderAsync("100%_a");

        Assert.Equal(2, removedIds.Count);
        Assert.Equal(
            [Path.Combine("100%_ab", "b.jpg")],
            (await store.QueryMediaAsync(new MediaQuery())).Select(record => record.StoredPath));
    }

    [Fact]
    public async Task TagsCanBeCreatedRenamedAndDeleted()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var first = await store.CreateTagAsync("  Travel  ");
        var second = await store.CreateTagAsync("风景");

        Assert.Equal("Travel", first.Name);

        var duplicate = await Assert.ThrowsAsync<InvalidOperationException>(
            () => store.CreateTagAsync("travel"));
        Assert.Equal("标签“travel”已存在。", duplicate.Message);

        await Assert.ThrowsAsync<ArgumentException>(() => store.CreateTagAsync("   "));
        await Assert.ThrowsAsync<ArgumentException>(() => store.CreateTagAsync(new string('x', 51)));

        await store.RenameTagAsync(first.Id, "travel");
        await Assert.ThrowsAsync<InvalidOperationException>(
            () => store.RenameTagAsync(second.Id, "TRAVEL"));

        var tags = await store.GetTagsAsync();
        Assert.Equal(
            ["travel", "风景"],
            tags.Select(tag => tag.Name).OrderBy(name => name, StringComparer.Ordinal));

        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);
        await store.AddTagToMediaAsync([inserted[0].Id], second.Id);
        Assert.Single(await store.GetAllMediaTagsAsync());

        await store.DeleteTagAsync(second.Id);

        Assert.Empty(await store.GetAllMediaTagsAsync());
        tags = await store.GetTagsAsync();
        Assert.Single(tags);
        Assert.Equal("travel", tags[0].Name);
    }

    [Fact]
    public async Task TagCountsAndMediaTagLookupTrackAssignments()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library("a.jpg", "a.jpg"),
            TestRecords.Library("b.jpg", "b.jpg")
        ]);

        var tag = await store.CreateTagAsync("精选");

        await store.AddTagToMediaAsync([inserted[0].Id, inserted[1].Id], tag.Id);
        await store.AddTagToMediaAsync([inserted[0].Id], tag.Id);

        var tags = await store.GetTagsAsync();
        Assert.Equal(2, tags.Single().MediaCount);

        var byMedia = await store.GetAllMediaTagsAsync();
        Assert.Equal(2, byMedia.Count);
        Assert.Equal("精选", byMedia[inserted[0].Id].Single().Name);

        await store.RemoveTagFromMediaAsync([inserted[0].Id], tag.Id);

        tags = await store.GetTagsAsync();
        Assert.Equal(1, tags.Single().MediaCount);
        byMedia = await store.GetAllMediaTagsAsync();
        Assert.Single(byMedia);
        Assert.True(byMedia.ContainsKey(inserted[1].Id));
    }

    [Fact]
    public async Task TagGroupsCanBeCreatedRenamedAndDeleted()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var scenes = await store.CreateTagGroupAsync("  Scenes  ");
        var styles = await store.CreateTagGroupAsync("Styles");

        Assert.Equal("Scenes", scenes.Name);

        var duplicate = await Assert.ThrowsAsync<InvalidOperationException>(
            () => store.CreateTagGroupAsync("scenes"));
        Assert.Equal("分组“scenes”已存在。", duplicate.Message);

        await Assert.ThrowsAsync<ArgumentException>(() => store.CreateTagGroupAsync("   "));
        await Assert.ThrowsAsync<ArgumentException>(() => store.CreateTagGroupAsync(new string('x', 51)));

        await store.RenameTagGroupAsync(scenes.Id, "places");
        await Assert.ThrowsAsync<InvalidOperationException>(
            () => store.RenameTagGroupAsync(styles.Id, "PLACES"));

        var groups = await store.GetTagGroupsAsync();
        Assert.Equal(
            ["places", "Styles"],
            groups.Select(group => group.Name).OrderBy(name => name, StringComparer.OrdinalIgnoreCase));

        var tag = await store.CreateTagAsync("Forest", scenes.Id);
        Assert.Equal(scenes.Id, tag.GroupId);
        Assert.Equal(scenes.Id, (await store.GetTagsAsync()).Single().GroupId);

        await store.DeleteTagGroupAsync(scenes.Id);

        Assert.DoesNotContain(await store.GetTagGroupsAsync(), group => group.Id == scenes.Id);
        Assert.Null((await store.GetTagsAsync()).Single().GroupId);
    }

    [Fact]
    public async Task TagsCanBeMovedBetweenTagGroups()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var scenes = await store.CreateTagGroupAsync("Scenes");
        var styles = await store.CreateTagGroupAsync("Styles");
        var tag = await store.CreateTagAsync("Forest");

        Assert.Null(tag.GroupId);

        await store.SetTagGroupAsync(tag.Id, scenes.Id);
        Assert.Equal(scenes.Id, (await store.GetTagsAsync()).Single().GroupId);

        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg")]);
        await store.AddTagToMediaAsync([inserted[0].Id], tag.Id);
        await store.SetTagGroupAsync(tag.Id, styles.Id);

        var byMedia = await store.GetAllMediaTagsAsync();
        Assert.Equal(styles.Id, byMedia[inserted[0].Id].Single().GroupId);

        await store.SetTagGroupAsync(tag.Id, null);
        Assert.Null((await store.GetTagsAsync()).Single().GroupId);

        await Assert.ThrowsAsync<InvalidOperationException>(() => store.SetTagGroupAsync(tag.Id, 12345));
        Assert.Equal("分组不存在。", (await Assert.ThrowsAsync<InvalidOperationException>(
            () => store.CreateTagAsync("Mono", 12345))).Message);
    }

    [Fact]
    public async Task LibrariesCreatedBeforeTagGroupsGainTheGroupColumn()
    {
        using var workspace = new TempDirectory();
        var library = new Library(workspace.Combine("Library"), "旧资源库");

        Directory.CreateDirectory(library.DataDirectory);

        await using (var connection = new SqliteConnection(
            new SqliteConnectionStringBuilder
            {
                DataSource = library.DatabasePath,
                Pooling = false
            }.ToString()))
        {
            await connection.OpenAsync();
            using var command = connection.CreateCommand();
            command.CommandText = """
                CREATE TABLE library_info (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO library_info (key, value) VALUES ('schema_version', '1');
                CREATE TABLE tags (
                    id   INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL UNIQUE COLLATE NOCASE
                );
                INSERT INTO tags (name) VALUES ('风景');
                """;
            await command.ExecuteNonQueryAsync();
        }

        using var store = new SqliteLibraryStore(library);
        await store.InitializeAsync();

        var group = await store.CreateTagGroupAsync("题材");
        var tag = Assert.Single(await store.GetTagsAsync());

        Assert.Equal("风景", tag.Name);
        Assert.Null(tag.GroupId);

        await store.SetTagGroupAsync(tag.Id, group.Id);

        Assert.Equal(group.Id, (await store.GetTagsAsync()).Single().GroupId);
    }

    [Fact]
    public async Task MetadataRoundTripAndUpsert()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync([TestRecords.Library("clip.mp4", "clip.mp4", kind: MediaKind.Video)]);
        var extractedAt = new DateTimeOffset(2024, 5, 1, 12, 0, 0, TimeSpan.Zero);

        await store.SaveMetadataAsync(inserted[0].Id, new MediaMetadata
        {
            Width = 1920,
            Height = 1080,
            Duration = TimeSpan.FromMilliseconds(12345),
            VideoCodec = "h264",
            AudioCodec = "aac",
            Bitrate = 8_000_000,
            FrameRate = 29.97,
            ExtractedAt = extractedAt
        });

        var metadata = await store.GetMetadataAsync(inserted[0].Id);

        Assert.NotNull(metadata);
        Assert.Equal(1920, metadata.Width);
        Assert.Equal(1080, metadata.Height);
        Assert.Equal(TimeSpan.FromMilliseconds(12345), metadata.Duration);
        Assert.Equal("h264", metadata.VideoCodec);
        Assert.Equal("aac", metadata.AudioCodec);
        Assert.Equal(8_000_000, metadata.Bitrate);
        Assert.Equal(29.97, metadata.FrameRate!.Value, 3);
        Assert.Equal(extractedAt, metadata.ExtractedAt);

        await store.SaveMetadataAsync(inserted[0].Id, new MediaMetadata
        {
            Width = 640,
            ExtractedAt = extractedAt.AddDays(1)
        });

        metadata = await store.GetMetadataAsync(inserted[0].Id);
        Assert.NotNull(metadata);
        Assert.Equal(640, metadata.Width);
        Assert.Null(metadata.Height);
        Assert.Null(metadata.Duration);
    }

    [Fact]
    public async Task FolderListingCountsMediaPerFolder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var externalFolder = Path.Combine(workspace.Path, "外部");

        await store.AddMediaAsync(
        [
            TestRecords.Library("root.jpg", "root.jpg"),
            TestRecords.Library(Path.Combine("旅行", "a.jpg"), "a.jpg"),
            TestRecords.Library(Path.Combine("旅行", "b.jpg"), "b.jpg"),
            TestRecords.Referenced(Path.Combine(externalFolder, "c.jpg"))
        ]);

        var folders = await store.GetFoldersAsync();

        Assert.Equal(3, folders.Count);

        var libraryRoot = folders.Single(entry =>
            entry.LocationKind == MediaLocationKind.Library && entry.Folder.Length == 0);
        Assert.Equal(1, libraryRoot.Count);

        Assert.Equal(
            2,
            folders.Single(entry =>
                entry.LocationKind == MediaLocationKind.Library && entry.Folder == "旅行").Count);

        Assert.Equal(
            1,
            folders.Single(entry =>
                entry.LocationKind == MediaLocationKind.Referenced && entry.Folder == externalFolder).Count);
    }

    [Fact]
    public async Task UpdateFileStateChangesSizeAndTimestamp()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg", 10)]);
        var newTimestamp = new DateTimeOffset(2025, 2, 3, 4, 5, 6, TimeSpan.Zero);

        await store.UpdateFileStateAsync(inserted[0].Id, 999, newTimestamp);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();
        Assert.Equal(999, record.SizeBytes);
        Assert.Equal(newTimestamp, record.LastWriteTime);
    }

    [Fact]
    public async Task TimestampsRoundTripThroughIsoStorage()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var localOffset = new DateTimeOffset(2024, 6, 7, 8, 9, 10, TimeSpan.FromHours(8));
        await store.AddMediaAsync([TestRecords.Library("a.jpg", "a.jpg", lastWriteTime: localOffset)]);

        var record = (await store.QueryMediaAsync(new MediaQuery())).Single();

        Assert.Equal(localOffset.ToUniversalTime(), record.LastWriteTime.ToUniversalTime());
    }

    [Fact]
    public async Task LargeIdListsAreProcessedInChunks()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var records = Enumerable.Range(0, 950)
            .Select(index => TestRecords.Library(
                Path.Combine("批量", $"{index:D4}.jpg"),
                $"{index:D4}.jpg"))
            .ToList();

        var inserted = await store.AddMediaAsync(records);
        var ids = inserted.Select(record => record.Id).ToList();

        Assert.Equal(950, ids.Count);

        await store.SetRatingAsync(ids, 4);
        Assert.Equal(950, await store.CountMediaAsync(new MediaQuery { MinRating = 4 }));

        var tag = await store.CreateTagAsync("批量");
        await store.AddTagToMediaAsync(ids, tag.Id);
        Assert.Equal(950, (await store.GetTagsAsync()).Single().MediaCount);

        await store.RemoveTagFromMediaAsync(ids, tag.Id);
        Assert.Equal(0, (await store.GetTagsAsync()).Single().MediaCount);

        await store.RemoveMediaAsync(ids);
        Assert.Equal(0, await store.CountMediaAsync(new MediaQuery()));
    }

    [Fact]
    public async Task VideosWithoutMetadataQueryReturnsPendingVideosInIdOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var inserted = await store.AddMediaAsync(
        [
            TestRecords.Library(Path.Combine("a", "known.mp4"), "known.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("a", "pending.mp4"), "pending.mp4", kind: MediaKind.Video),
            TestRecords.Library(Path.Combine("a", "photo.jpg"), "photo.jpg"),
            TestRecords.Library(Path.Combine("b", "other.mp4"), "other.mp4", kind: MediaKind.Video)
        ]);

        var ids = inserted.ToDictionary(record => record.FileName, record => record.Id);

        // An analysed video, even one that produced no usable value, is not pending any more.
        await store.SaveMetadataAsync(
            ids["known.mp4"],
            new MediaMetadata { Duration = TimeSpan.FromSeconds(12) });
        await store.SaveMetadataAsync(ids["pending.mp4"], new MediaMetadata());

        var everything = new MediaQuery();
        var folderA = new MediaQuery { LocationKind = MediaLocationKind.Library, Folder = "a" };

        Assert.Equal(1, await store.CountVideosWithoutMetadataAsync(everything));
        Assert.Equal(
            ["other.mp4"],
            (await store.QueryVideosWithoutMetadataAsync(everything, 0, 10)).Select(record => record.FileName));

        // The scope limits the result to one folder, and the cursor advances by media id.
        Assert.Empty(await store.QueryVideosWithoutMetadataAsync(folderA, 0, 10));
        Assert.Equal(0, await store.CountVideosWithoutMetadataAsync(folderA));

        Assert.Empty(await store.QueryVideosWithoutMetadataAsync(everything, ids["other.mp4"], 10));
        Assert.Single(await store.QueryVideosWithoutMetadataAsync(everything, 0, 1));
    }

    [Fact]
    public async Task QueryDoesNotRunOnTheCallingThread()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        // Enough rows that the query cannot possibly finish within the few microseconds before the
        // assertion: the caller must get an unfinished task instead of a completed one.
        var records = Enumerable.Range(0, 1500)
            .Select(index =>
            {
                var name = $"video{index:D4}.mp4";
                return TestRecords.Library(name, name, kind: MediaKind.Video);
            })
            .ToList();

        await store.AddMediaAsync(records);

        var task = store.QueryMediaAsync(new MediaQuery { SortField = MediaSortField.Duration });

        // Microsoft.Data.Sqlite runs every command synchronously, so a query that is not moved to a
        // worker thread would be finished here — and the whole read would have blocked this thread,
        // which is the UI thread in the running application.
        Assert.False(task.IsCompleted, "读取数据库必须离开调用线程，否则排序时会卡住界面");

        Assert.Equal(1500, (await task).Count);
    }

    [Fact]
    public async Task NewLibraryHasNoFolderOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        var state = await store.GetFolderOrderAsync();

        Assert.Equal(FolderSortMode.Name, state.Mode);
        Assert.Empty(state.Folders);
    }

    [Fact]
    public async Task FolderOrderSurvivesReopeningTheLibrary()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);

        using (var store = await TestLibrary.OpenStoreAsync(library))
        {
            await store.SaveFolderOrderAsync(
                new FolderOrderState(FolderSortMode.Manual, ["旅行", "照片", "Alpha"]));

            var saved = await store.GetFolderOrderAsync();

            Assert.Equal(FolderSortMode.Manual, saved.Mode);
            Assert.Equal(["旅行", "照片", "Alpha"], saved.Folders);
        }

        using var reopened = new SqliteLibraryStore(library);
        await reopened.InitializeAsync();

        var state = await reopened.GetFolderOrderAsync();

        Assert.Equal(FolderSortMode.Manual, state.Mode);
        Assert.Equal(["旅行", "照片", "Alpha"], state.Folders);
    }

    [Fact]
    public async Task SavingFolderOrderReplacesModeAndOrder()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.SaveFolderOrderAsync(new FolderOrderState(FolderSortMode.Manual, ["b", "a"]));
        await store.SaveFolderOrderAsync(new FolderOrderState(FolderSortMode.Name, ["a"]));

        var state = await store.GetFolderOrderAsync();

        Assert.Equal(FolderSortMode.Name, state.Mode);
        Assert.Equal(["a"], state.Folders);
    }

    [Fact]
    public async Task FolderOrderSkipsBlankAndRepeatedEntries()
    {
        using var workspace = new TempDirectory();
        var library = await TestLibrary.CreateAsync(workspace);
        using var store = await TestLibrary.OpenStoreAsync(library);

        await store.SaveFolderOrderAsync(
            new FolderOrderState(FolderSortMode.Manual, ["旅行", " ", "旅行", "照片"]));

        Assert.Equal(["旅行", "照片"], (await store.GetFolderOrderAsync()).Folders);
    }
}
