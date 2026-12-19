using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using Microsoft.Data.Sqlite;
using SkiaSharp;

namespace FrameShelf.FixtureGen;

/// <summary>
/// 用归档的 WPF 实现（LibraryService / SqliteLibraryStore / ImportService /
/// MediaInfoMetadataService / MetadataIndexer / ThumbnailService 等公开 API）
/// 在现场生成一份最小的 legacy-library 夹具，并在生成后用旧版 LibraryService
/// 重新打开夹具、把读回的每一张表与清单逐项比对。
///
/// 用法：
///   dotnet run --project legacy/wpf/tests/FrameShelf.FixtureGen -- &lt;输出目录&gt;
/// 输出目录名包含 "manual" 时生成 folder_sort_mode = manual 且带置顶顺序的夹具，
/// 否则生成 folder_sort_mode = name 的夹具；也可用 --manual / --name 显式覆盖。
/// 清单写到与输出目录同级的 "&lt;输出目录名&gt;.manifest.json"。
/// </summary>
internal static class Program
{
    private const string LibraryName = "夹具资源库";
    private const string MissingRelativePath = @"10月\IMG_0002.png";
    private static readonly string[] ManualFolderOrder = ["视频", "2月", "10月", "待整理"];

    private static readonly JsonSerializerOptions ManifestJsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping
    };

    public static async Task<int> Main(string[] args)
    {
        Console.OutputEncoding = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false);

        try
        {
            if (!TryParseArguments(args, out var outputArgument, out var manualOverride))
            {
                Console.Error.WriteLine(
                    "用法: dotnet run --project legacy/wpf/tests/FrameShelf.FixtureGen -- <输出目录> [--manual|--name]");
                return 2;
            }

            var finalRoot = Path.TrimEndingDirectorySeparator(Path.GetFullPath(outputArgument));

            if (string.Equals(Path.GetPathRoot(finalRoot), finalRoot, StringComparison.OrdinalIgnoreCase))
            {
                throw new InvalidOperationException("输出目录不能是驱动器根目录。");
            }

            if (File.Exists(finalRoot))
            {
                throw new InvalidOperationException($"输出路径是一个文件：{finalRoot}");
            }

            var manual = manualOverride
                ?? Path.GetFileName(finalRoot).Contains("manual", StringComparison.OrdinalIgnoreCase);

            await GenerateAsync(finalRoot, manual);
            return 0;
        }
        catch (Exception exception)
        {
            Console.Error.WriteLine("生成夹具失败：" + exception);
            return 1;
        }
    }

    private static bool TryParseArguments(string[] args, out string outputArgument, out bool? manualOverride)
    {
        outputArgument = string.Empty;
        manualOverride = null;

        if (args.Length == 0 || string.IsNullOrWhiteSpace(args[0]))
        {
            return false;
        }

        outputArgument = args[0];

        for (var index = 1; index < args.Length; index++)
        {
            switch (args[index])
            {
                case "--manual":
                    manualOverride = true;
                    break;
                case "--name":
                    manualOverride = false;
                    break;
                default:
                    return false;
            }
        }

        return true;
    }

    private static async Task GenerateAsync(string finalRoot, bool manualMode)
    {
        var manifestPath = finalRoot + ".manifest.json";

        // 只清理命令行指定的输出目录与对应清单；不触碰任何其它资源库。
        if (Directory.Exists(finalRoot))
        {
            Directory.Delete(finalRoot, recursive: true);
        }

        if (File.Exists(manifestPath))
        {
            File.Delete(manifestPath);
        }

        Directory.CreateDirectory(finalRoot);

        var tempRoot = Path.Combine(
            Path.GetTempPath(),
            "FrameShelf.FixtureGen",
            Guid.NewGuid().ToString("N"));
        var sourcesRoot = Path.Combine(tempRoot, "sources");
        var stagingLibraryRoot = Path.Combine(tempRoot, "library");
        Directory.CreateDirectory(sourcesRoot);

        try
        {
            // 1. 现场生成小体积媒体源文件。
            var sourceRootJpg = Path.Combine(sourcesRoot, "root.jpg");
            var sourceImg0001 = Path.Combine(sourcesRoot, "IMG_0001.jpg");
            var sourceImg0003 = Path.Combine(sourcesRoot, "IMG_0003.jpg");
            var sourceImg0002 = Path.Combine(sourcesRoot, "IMG_0002.png");
            var sourceClip = Path.Combine(sourcesRoot, "clip.mp4");
            var sourceClipShort = Path.Combine(sourcesRoot, "clip_short.mp4");
            var sourceBroken = Path.Combine(sourcesRoot, "broken.mp4");

            WriteImage(sourceRootJpg, SKEncodedImageFormat.Jpeg, 160, 120, quality: 82,
                new SKColor(214, 69, 65), new SKColor(250, 224, 152));
            WriteImage(sourceImg0001, SKEncodedImageFormat.Jpeg, 240, 160, quality: 82,
                new SKColor(46, 134, 171), new SKColor(162, 218, 183));
            WriteImage(sourceImg0003, SKEncodedImageFormat.Jpeg, 320, 240, quality: 82,
                new SKColor(94, 84, 142), new SKColor(244, 200, 110));
            WriteImage(sourceImg0002, SKEncodedImageFormat.Png, 200, 150, quality: 100,
                new SKColor(234, 168, 54), new SKColor(84, 121, 100));

            var usedFfmpeg = await TryGenerateVideosWithFfmpegAsync(sourceClip, sourceClipShort);

            if (!usedFfmpeg)
            {
                Console.Error.WriteLine(
                    "警告：PATH 中未找到可用的 ffmpeg（或生成失败），改用内嵌的 1 秒 MP4 样本作为视频源。");
                File.WriteAllBytes(sourceClip, FallbackVideo.TinyMp4Bytes);
                File.WriteAllBytes(sourceClipShort, FallbackVideo.TinyMp4Bytes);
            }

            // 不可识别的 .mp4 内容：文件存在但 MediaInfo 读不到任何信息，
            // 由旧版 VideoDurationReader 写入一条除 extracted_at 外全为 NULL 的空元数据行。
            var brokenBytes = Encoding.ASCII.GetBytes(
                "FrameShelf legacy fixture: intentionally unreadable mp4 placeholder, not a real container.\n");
            File.WriteAllBytes(sourceBroken, brokenBytes);

            // 外部引用指向夹具目录内的真实文件。先放到最终目录（而不是暂存库目录），
            // 这样 ImportService 在暂存库上以 Reference 模式导入时会记录最终绝对路径。
            var externalRefPath = Path.Combine(finalRoot, "external", "ref.jpg");
            Directory.CreateDirectory(Path.GetDirectoryName(externalRefPath)!);
            WriteImage(externalRefPath, SKEncodedImageFormat.Jpeg, 120, 90, quality: 82,
                new SKColor(45, 106, 79), new SKColor(208, 232, 165));

            // 2. 在临时目录用旧版服务/存储建立资源库并写入全部数据。
            await BuildStagingLibraryAsync(
                stagingLibraryRoot,
                sourcesRoot,
                externalRefPath,
                manualMode);

            // 3. WAL 收尾后把暂存库内容复制到输出目录（保留 file 时间戳与 external/ref.jpg）。
            CheckpointAndRemoveWal(Path.Combine(stagingLibraryRoot, ".frameshelf", "library.db"));
            CopyDirectoryContents(stagingLibraryRoot, finalRoot);
            SetHiddenBestEffort(Path.Combine(finalRoot, ".frameshelf"));

            // 4. 用旧版 LibraryService 重新打开夹具，读回各表形成清单。
            var snapshot = await ReadSnapshotAsync(finalRoot);
            ValidateSnapshot(snapshot, finalRoot, manualMode, usedFfmpeg);

            var manifestJson = JsonSerializer.Serialize(snapshot, ManifestJsonOptions);
            await File.WriteAllTextAsync(manifestPath, manifestJson + "\n", new UTF8Encoding(false));

            // 5. 再次打开夹具，逐项比对读回结果与磁盘上的清单；不一致则失败（非零退出）。
            var secondSnapshot = await ReadSnapshotAsync(finalRoot);
            var manifestNode = JsonNode.Parse(await File.ReadAllTextAsync(manifestPath));
            var snapshotNode = JsonNode.Parse(JsonSerializer.Serialize(secondSnapshot, ManifestJsonOptions));

            if (!JsonNode.DeepEquals(manifestNode, snapshotNode))
            {
                throw new InvalidOperationException(
                    "自检失败：重新打开夹具读回的数据库内容与清单文件不一致。");
            }

            CheckpointAndRemoveWal(Path.Combine(finalRoot, ".frameshelf", "library.db"));

            var totalBytes = Directory.EnumerateFiles(finalRoot, "*", SearchOption.AllDirectories)
                .Sum(path => new FileInfo(path).Length);

            Console.WriteLine(
                $"已生成夹具：{finalRoot}（排序方式={(manualMode ? "manual" : "name")}，" +
                $"媒体={snapshot.Media.Count}，标签={snapshot.Tags.Count}，分组={snapshot.TagGroups.Count}，" +
                $"标记={snapshot.Markers.Count}，缩略图={snapshot.Thumbnails.Count}，" +
                $"体积={totalBytes} 字节，视频源={(usedFfmpeg ? "ffmpeg" : "内嵌回退样本")}）");
            Console.WriteLine($"清单：{manifestPath}");
            Console.WriteLine("自检通过：LibraryService 重新打开后各表内容与清单逐项一致。");
        }
        finally
        {
            TryDeleteDirectory(tempRoot);
        }
    }

    private static async Task BuildStagingLibraryAsync(
        string stagingRoot,
        string sourcesRoot,
        string externalRefPath,
        bool manualMode)
    {
        var libraryService = new LibraryService();
        var library = await libraryService.CreateAsync(stagingRoot, LibraryName);

        using var store = await libraryService.OpenStoreAsync(library);
        var organizer = new LibraryOrganizer();

        // 多层级文件夹（含数字名称用于自然排序）与空文件夹，全部走旧版 LibraryOrganizer。
        await organizer.CreateFolderAsync(library, null, "2月");
        await organizer.CreateFolderAsync(library, "2月", "2024");
        await organizer.CreateFolderAsync(library, @"2月\2024", "春游");
        await organizer.CreateFolderAsync(library, null, "10月");
        await organizer.CreateFolderAsync(library, null, "视频");
        await organizer.CreateFolderAsync(library, null, "待整理");

        var importer = new ImportService(new FolderScanner());

        async Task ImportCopyAsync(string sourcePath, string targetFolder)
        {
            var result = await importer.ImportAsync(
                library,
                store,
                new ImportRequest
                {
                    SourcePaths = [sourcePath],
                    Mode = ImportMode.Copy,
                    TargetFolder = targetFolder,
                    Recursive = false
                });

            if (result.ImportedCount != 1 || result.SkippedCount != 0 || result.FailedCount != 0)
            {
                throw new InvalidOperationException(
                    $"导入 {Path.GetFileName(sourcePath)} 失败：" +
                    $"imported={result.ImportedCount}, skipped={result.SkippedCount}, " +
                    $"failed={result.FailedCount}, errors={string.Join("; ", result.Errors)}");
            }
        }

        await ImportCopyAsync(Path.Combine(sourcesRoot, "root.jpg"), string.Empty);
        await ImportCopyAsync(Path.Combine(sourcesRoot, "IMG_0001.jpg"), @"2月\2024\春游");
        await ImportCopyAsync(Path.Combine(sourcesRoot, "IMG_0003.jpg"), @"2月\2024\春游");
        await ImportCopyAsync(Path.Combine(sourcesRoot, "IMG_0002.png"), "10月");
        await ImportCopyAsync(Path.Combine(sourcesRoot, "clip.mp4"), "视频");
        await ImportCopyAsync(Path.Combine(sourcesRoot, "clip_short.mp4"), "视频");
        await ImportCopyAsync(Path.Combine(sourcesRoot, "broken.mp4"), "视频");

        // 外部引用：暂存资源库根目录不同于最终输出目录，因此 ImportService 以 Reference 模式
        // 记录最终绝对路径，而不是把它当作库内文件复制。
        var referenceResult = await importer.ImportAsync(
            library,
            store,
            new ImportRequest
            {
                SourcePaths = [externalRefPath],
                Mode = ImportMode.Reference,
                TargetFolder = null,
                Recursive = false
            });

        if (referenceResult.ImportedCount != 1 || referenceResult.SkippedCount != 0 || referenceResult.FailedCount != 0)
        {
            throw new InvalidOperationException(
                $"导入外部引用失败：imported={referenceResult.ImportedCount}, " +
                $"skipped={referenceResult.SkippedCount}, failed={referenceResult.FailedCount}, " +
                $"errors={string.Join("; ", referenceResult.Errors)}");
        }

        var records = await store.QueryMediaAsync(new MediaQuery());

        MediaRecord FindLibrary(string storedPath) =>
            records.Single(record =>
                record.LocationKind == MediaLocationKind.Library
                && string.Equals(record.StoredPath, storedPath, StringComparison.OrdinalIgnoreCase));

        MediaRecord FindReferenced(string fullPath) =>
            records.Single(record =>
                record.LocationKind == MediaLocationKind.Referenced
                && string.Equals(record.StoredPath, fullPath, StringComparison.OrdinalIgnoreCase));

        var rootJpg = FindLibrary("root.jpg");
        var img0001 = FindLibrary(@"2月\2024\春游\IMG_0001.jpg");
        var img0003 = FindLibrary(@"2月\2024\春游\IMG_0003.jpg");
        var img0002 = FindLibrary(MissingRelativePath);
        var clip = FindLibrary(@"视频\clip.mp4");
        var clipShort = FindLibrary(@"视频\clip_short.mp4");
        var broken = FindLibrary(@"视频\broken.mp4");
        var externalRef = FindReferenced(externalRefPath);

        // 评分覆盖 0（未评分）与 1–5。
        await store.SetRatingAsync([rootJpg.Id], 5);
        await store.SetRatingAsync([img0001.Id], 3);
        await store.SetRatingAsync([img0003.Id], 1);
        await store.SetRatingAsync([clip.Id], 4);
        await store.SetRatingAsync([clipShort.Id], 2);
        // img0002、broken、externalRef 保持默认的 0（未评分）。

        // 标签分组：两个有标签的分组 + 一个空分组；另有一个未分组标签。
        var groupTheme = await store.CreateTagGroupAsync("题材");
        var groupState = await store.CreateTagGroupAsync("状态");
        var groupEmpty = await store.CreateTagGroupAsync("空分组");

        var tagLandscape = await store.CreateTagAsync("风景", groupTheme.Id);
        var tagPeople = await store.CreateTagAsync("人物", groupTheme.Id);
        var tagFeatured = await store.CreateTagAsync("精选", groupState.Id);
        var tagDraft = await store.CreateTagAsync("草稿", groupState.Id);
        var tagPending = await store.CreateTagAsync("待整理");

        // 媒体—标签关联：跨分组、未分组、同一标签多个媒体、同一媒体多个标签。
        await store.AddTagToMediaAsync([rootJpg.Id, img0001.Id], tagLandscape.Id);
        await store.AddTagToMediaAsync([img0001.Id], tagPeople.Id);
        await store.AddTagToMediaAsync([rootJpg.Id, clip.Id], tagFeatured.Id);
        await store.AddTagToMediaAsync([img0003.Id, broken.Id], tagDraft.Id);
        await store.AddTagToMediaAsync([img0002.Id, clipShort.Id, externalRef.Id], tagPending.Id);

        // 同一个视频的多个进度标记，含空备注。
        await store.AddMarkerAsync(clip.Id, 500, "开场");
        await store.AddMarkerAsync(clip.Id, 1000, "转场");
        await store.AddMarkerAsync(clip.Id, 1500, string.Empty);

        // 图片元数据：与旧版 DetailViewModel 相同，使用 MediaInfoMetadataService 提取并保存宽高。
        var metadataService = new MediaInfoMetadataService();

        foreach (var record in records.Where(record => record.Kind == MediaKind.Image))
        {
            var fullPath = record.ResolvePath(library.RootPath);

            if (!File.Exists(fullPath))
            {
                continue;
            }

            var metadata = await metadataService.ExtractAsync(fullPath, MediaKind.Image);

            if (metadata is not null)
            {
                await store.SaveMetadataAsync(record.Id, metadata);
            }
        }

        // 视频元数据：走旧版 MetadataIndexer -> VideoDurationReader。合法视频写入完整元数据，
        // 损坏的 broken.mp4 走到 SaveMetadataAsync(new MediaMetadata { ExtractedAt = ... })
        // 的空行分支。
        using (var indexer = new MetadataIndexer(library, store, new MediaInfoMetadataService()))
        {
            indexer.Request(new MediaQuery
            {
                LocationKind = MediaLocationKind.Library,
                Folder = "视频",
                IncludeSubfolders = false
            });
            await indexer.WaitForIdleAsync();
        }

        // 顶层文件夹排序：两个夹具分别覆盖 folder_sort_mode 的两种取值。
        if (manualMode)
        {
            await store.SaveFolderOrderAsync(new FolderOrderState(FolderSortMode.Manual, ManualFolderOrder));
        }
        else
        {
            await store.SaveFolderOrderAsync(new FolderOrderState(FolderSortMode.Name, []));
        }

        // 模拟导入后库内文件被外部删除：保留数据库记录，磁盘文件消失。
        var missingFullPath = Path.Combine(library.RootPath, MissingRelativePath);

        if (!File.Exists(missingFullPath))
        {
            throw new InvalidOperationException($"预期存在待删除的库内文件：{missingFullPath}");
        }

        File.Delete(missingFullPath);

        // 用旧版 ThumbnailService 生成缩略图（Shell -> 视频 ffmpeg / 图片 SkiaSharp）；
        // 已删除的文件返回 null，损坏的 broken.mp4 各生成器均会失败而跳过。
        var thumbnailService = new ThumbnailService(new FixtureSettings());
        var generatedThumbnails = 0;

        foreach (var record in records)
        {
            var mediaPath = record.ResolvePath(library.RootPath);

            if (!File.Exists(mediaPath))
            {
                continue;
            }

            var thumbnailPath = await thumbnailService.GetThumbnailAsync(library, record);

            if (thumbnailPath is null)
            {
                Console.Error.WriteLine(
                    $"提示：未能为媒体 id={record.Id}（{record.FileName}）生成缩略图，已跳过。");
                continue;
            }

            var bytes = await File.ReadAllBytesAsync(thumbnailPath);

            if (bytes.Length < 3 || bytes[0] != 0xFF || bytes[1] != 0xD8 || bytes[2] != 0xFF)
            {
                throw new InvalidOperationException(
                    $"缩略图不是 JPEG 字节流（FF D8 FF）：{thumbnailPath}");
            }

            generatedThumbnails++;
        }

        if (generatedThumbnails == 0)
        {
            Console.Error.WriteLine("警告：旧版 ThumbnailService 未生成任何缩略图，夹具将不包含缩略图缓存。");
        }

        // 等待可能的后台缓存检查/访问时间更新落盘。
        await Task.Delay(50);
    }

    private static async Task<ManifestDocument> ReadSnapshotAsync(string rootPath)
    {
        var libraryService = new LibraryService();
        var library = await libraryService.OpenAsync(rootPath);

        using var manifestDocument = JsonDocument.Parse(await File.ReadAllTextAsync(library.ManifestPath));
        var manifestRoot = manifestDocument.RootElement;
        var formatVersion = manifestRoot.GetProperty("formatVersion").GetInt32();
        var name = manifestRoot.GetProperty("name").GetString()
            ?? throw new InvalidOperationException("library.json 缺少 name。");
        var createdAt = manifestRoot.GetProperty("createdAt").GetString()
            ?? throw new InvalidOperationException("library.json 缺少 createdAt。");

        var snapshot = new ManifestDocument
        {
            Library = new LibrarySnapshot
            {
                FormatVersion = formatVersion,
                Name = name,
                CreatedAt = createdAt
            }
        };

        using var store = await libraryService.OpenStoreAsync(library);

        var records = (await store.QueryMediaAsync(new MediaQuery()))
            .OrderBy(record => record.Id)
            .ToList();

        foreach (var record in records)
        {
            var metadata = await store.GetMetadataAsync(record.Id);
            var markers = await store.GetMarkersAsync(record.Id);

            snapshot.Media.Add(new MediaSnapshot
            {
                Id = record.Id,
                LocationKind = (int)record.LocationKind,
                StoredPath = record.StoredPath,
                Folder = record.Folder,
                FileName = record.FileName,
                Kind = (int)record.Kind,
                SizeBytes = record.SizeBytes,
                ModifiedAt = FormatTimestamp(record.LastWriteTime),
                ImportedAt = FormatTimestamp(record.ImportedAt),
                Rating = record.Rating,
                Metadata = metadata is null
                    ? null
                    : new MetadataSnapshot
                    {
                        Width = metadata.Width,
                        Height = metadata.Height,
                        DurationMs = metadata.Duration is { } duration
                            ? (long)duration.TotalMilliseconds
                            : null,
                        VideoCodec = metadata.VideoCodec,
                        AudioCodec = metadata.AudioCodec,
                        Bitrate = metadata.Bitrate,
                        FrameRate = metadata.FrameRate,
                        ExtractedAt = FormatTimestamp(metadata.ExtractedAt)
                    }
            });

            foreach (var marker in markers)
            {
                snapshot.Markers.Add(new MarkerSnapshot
                {
                    Id = marker.Id,
                    MediaId = marker.MediaId,
                    PositionMs = marker.PositionMs,
                    Note = marker.Note,
                    CreatedAt = FormatTimestamp(marker.CreatedAt)
                });
            }
        }

        var groups = await store.GetTagGroupsAsync();

        foreach (var group in groups)
        {
            snapshot.TagGroups.Add(new TagGroupSnapshot
            {
                Id = group.Id,
                Name = group.Name
            });
        }

        var tags = await store.GetTagsAsync();

        foreach (var tag in tags)
        {
            snapshot.Tags.Add(new TagSnapshot
            {
                Id = tag.Id,
                Name = tag.Name,
                GroupId = tag.GroupId,
                MediaCount = tag.MediaCount
            });
        }

        var mediaTags = await store.GetAllMediaTagsAsync();

        foreach (var pair in mediaTags.OrderBy(entry => entry.Key).ThenBy(entry => entry.Value.Min(tag => tag.Id)))
        {
            foreach (var tag in pair.Value.OrderBy(tag => tag.Id))
            {
                snapshot.MediaTags.Add(new MediaTagSnapshot
                {
                    MediaId = pair.Key,
                    TagId = tag.Id
                });
            }
        }

        snapshot.MediaTags.Sort(static (left, right) =>
        {
            var mediaComparison = left.MediaId.CompareTo(right.MediaId);
            return mediaComparison != 0 ? mediaComparison : left.TagId.CompareTo(right.TagId);
        });

        snapshot.Markers.Sort(static (left, right) =>
        {
            var mediaComparison = left.MediaId.CompareTo(right.MediaId);

            if (mediaComparison != 0)
            {
                return mediaComparison;
            }

            var positionComparison = left.PositionMs.CompareTo(right.PositionMs);
            return positionComparison != 0 ? positionComparison : left.Id.CompareTo(right.Id);
        });

        var folderOrderState = await store.GetFolderOrderAsync();
        snapshot.Library.FolderSortMode = folderOrderState.Mode == FolderSortMode.Manual ? "manual" : "name";
        snapshot.Library.PhysicalFolders = new LibraryOrganizer().GetFolders(library).ToList();

        // 用只读查询读取各表行数、library_info 原始键值与 folder_order 位置。
        snapshot.Library.LibraryInfo = new Dictionary<string, string>();
        snapshot.Library.RowCounts = new Dictionary<string, int>();

        using (var connection = OpenConnection(library.DatabasePath))
        {
            using (var info = connection.CreateCommand())
            {
                info.CommandText = "SELECT key, value FROM library_info ORDER BY key;";
                using var reader = info.ExecuteReader();

                while (reader.Read())
                {
                    snapshot.Library.LibraryInfo[reader.GetString(0)] = reader.GetString(1);
                }
            }

            if (!snapshot.Library.LibraryInfo.TryGetValue("schema_version", out var schemaText)
                || !int.TryParse(schemaText, NumberStyles.Integer, CultureInfo.InvariantCulture, out var schemaVersion))
            {
                throw new InvalidOperationException("library_info 缺少或包含非法 schema_version。");
            }

            snapshot.Library.SchemaVersion = schemaVersion;

            foreach (var table in new[]
                     {
                         "library_info", "media", "media_metadata", "tag_groups",
                         "tags", "media_tags", "media_markers", "folder_order"
                     })
            {
                using var count = connection.CreateCommand();
                count.CommandText = $"SELECT COUNT(*) FROM {table};";
                snapshot.Library.RowCounts[table] = Convert.ToInt32(
                    count.ExecuteScalar(),
                    CultureInfo.InvariantCulture);
            }

            snapshot.Library.FolderOrder = [];
            using (var order = connection.CreateCommand())
            {
                order.CommandText = "SELECT folder, position FROM folder_order ORDER BY position, folder;";
                using var reader = order.ExecuteReader();

                while (reader.Read())
                {
                    snapshot.Library.FolderOrder.Add(new FolderOrderEntry
                    {
                        Folder = reader.GetString(0),
                        Position = reader.GetInt32(1)
                    });
                }
            }
        }

        snapshot.Thumbnails = [];
        var thumbnailFiles = new List<(long MediaId, string Path)>();

        if (Directory.Exists(library.ThumbnailDirectory))
        {
            foreach (var thumbnailPath in Directory.EnumerateFiles(
                         library.ThumbnailDirectory,
                         "*.jpg",
                         SearchOption.TopDirectoryOnly))
            {
                var stem = Path.GetFileNameWithoutExtension(thumbnailPath);

                if (!long.TryParse(stem, NumberStyles.Integer, CultureInfo.InvariantCulture, out var mediaId))
                {
                    throw new InvalidOperationException(
                        $"缩略图文件名不符合 <media.id>.jpg 约定：{thumbnailPath}");
                }

                thumbnailFiles.Add((mediaId, thumbnailPath));
            }
        }

        thumbnailFiles.Sort(static (left, right) => left.MediaId.CompareTo(right.MediaId));

        foreach (var (mediaId, thumbnailPath) in thumbnailFiles)
        {
            var bytes = await File.ReadAllBytesAsync(thumbnailPath);

            snapshot.Thumbnails.Add(new ThumbnailSnapshot
            {
                MediaId = mediaId,
                FileName = Path.GetFileName(thumbnailPath),
                SizeBytes = bytes.Length,
                Sha256 = Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant(),
                IsJpeg = bytes.Length >= 3
                    && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
            });
        }

        return snapshot;
    }

    private static void ValidateSnapshot(
        ManifestDocument snapshot,
        string rootPath,
        bool manualMode,
        bool usedFfmpeg)
    {
        var errors = new List<string>();

        void Expect(bool condition, string message)
        {
            if (!condition)
            {
                errors.Add(message);
            }
        }

        var library = snapshot.Library;

        Expect(library.FormatVersion == 1, $"library.json formatVersion 应为 1，实际 {library.FormatVersion}");
        Expect(library.Name == LibraryName, $"library.json name 应为 {LibraryName}，实际 {library.Name}");
        Expect(!string.IsNullOrWhiteSpace(library.CreatedAt), "library.json createdAt 为空");
        Expect(library.SchemaVersion == 1, $"schema_version 应为 1，实际 {library.SchemaVersion}");
        Expect(library.RowCounts.GetValueOrDefault("library_info") == 2,
            $"library_info 行数应为 2，实际 {library.RowCounts.GetValueOrDefault("library_info")}");
        Expect(library.RowCounts.GetValueOrDefault("media") == 8,
            $"media 行数应为 8，实际 {library.RowCounts.GetValueOrDefault("media")}");
        Expect(library.RowCounts.GetValueOrDefault("media_metadata") == 8,
            $"media_metadata 行数应为 8，实际 {library.RowCounts.GetValueOrDefault("media_metadata")}");
        Expect(library.RowCounts.GetValueOrDefault("tag_groups") == 3,
            $"tag_groups 行数应为 3，实际 {library.RowCounts.GetValueOrDefault("tag_groups")}");
        Expect(library.RowCounts.GetValueOrDefault("tags") == 5,
            $"tags 行数应为 5，实际 {library.RowCounts.GetValueOrDefault("tags")}");
        Expect(library.RowCounts.GetValueOrDefault("media_tags") == 10,
            $"media_tags 行数应为 10，实际 {library.RowCounts.GetValueOrDefault("media_tags")}");
        Expect(library.RowCounts.GetValueOrDefault("media_markers") == 3,
            $"media_markers 行数应为 3，实际 {library.RowCounts.GetValueOrDefault("media_markers")}");
        Expect(library.RowCounts.GetValueOrDefault("folder_order") == (manualMode ? 4 : 0),
            $"folder_order 行数应为 {(manualMode ? 4 : 0)}，实际 {library.RowCounts.GetValueOrDefault("folder_order")}");

        Expect(library.FolderSortMode == (manualMode ? "manual" : "name"),
            $"folder_sort_mode 应为 {(manualMode ? "manual" : "name")}，实际 {library.FolderSortMode}");

        if (manualMode)
        {
            Expect(library.FolderOrder.Select(entry => entry.Folder).SequenceEqual(ManualFolderOrder),
                "manual 夹具的 folder_order 与预期置顶顺序不一致");
            Expect(library.FolderOrder.Select(entry => entry.Position).SequenceEqual(Enumerable.Range(0, ManualFolderOrder.Length)),
                "manual 夹具的 folder_order.position 应从 0 连续递增");
        }
        else
        {
            Expect(library.FolderOrder.Count == 0, "name 夹具不应包含 folder_order 行");
        }

        var media = snapshot.Media;
        Expect(media.Count == 8, $"媒体条数应为 8，实际 {media.Count}");
        Expect(media.Count(record => record.Kind == 0) >= 3,
            "图片媒体应至少有 3 条");
        Expect(media.Count(record => record.Kind == 1) >= 2,
            "视频媒体应至少有 2 条");

        Expect(media.Any(record => record.LocationKind == 0 && record.Folder.Length == 0),
            "应存在位于资源库根目录的媒体（folder = ''）");
        Expect(media.Any(record => record.Folder == @"2月\2024\春游"),
            "应存在至少三层的文件夹路径 2月\\2024\\春游");
        Expect(media.Any(record => record.Folder.StartsWith(@"2月\", StringComparison.Ordinal)),
            "应存在数字名称文件夹 2月 下的媒体");

        Expect(Directory.Exists(Path.Combine(rootPath, "2月", "2024", "春游")),
            "磁盘上缺少多层级文件夹 2月\\2024\\春游");
        Expect(Directory.Exists(Path.Combine(rootPath, "10月")), "磁盘上缺少数字名称文件夹 10月");
        Expect(Directory.Exists(Path.Combine(rootPath, "待整理"))
               && !Directory.EnumerateFileSystemEntries(Path.Combine(rootPath, "待整理")).Any(),
            "磁盘上缺少空文件夹 待整理");

        var missingRecord = media.SingleOrDefault(record =>
            record.LocationKind == 0
            && string.Equals(record.StoredPath, MissingRelativePath, StringComparison.OrdinalIgnoreCase));
        Expect(missingRecord is not null, $"缺少被删除文件的记录 {MissingRelativePath}");
        Expect(missingRecord is not null
               && !File.Exists(Path.Combine(rootPath, missingRecord.StoredPath)),
            "被删除的库内媒体文件仍存在于磁盘上");

        var existingLibraryRecords = media
            .Where(record => record.LocationKind == 0 && !string.Equals(record.StoredPath, MissingRelativePath, StringComparison.OrdinalIgnoreCase))
            .ToList();
        Expect(existingLibraryRecords.All(record => File.Exists(Path.Combine(rootPath, record.StoredPath))),
            "除被删除的记录外，其余库内媒体文件都应存在于磁盘上");

        var referenced = media.Where(record => record.LocationKind == 1).ToList();
        Expect(referenced.Count == 1, $"外部引用应恰有 1 条，实际 {referenced.Count}");

        if (referenced.Count == 1)
        {
            var external = referenced[0];
            Expect(Path.IsPathRooted(external.StoredPath), "外部引用 path 应为绝对路径");
            Expect(external.Folder == (Path.GetDirectoryName(external.StoredPath) ?? string.Empty),
                "外部引用 folder 应为绝对目录");
            Expect(external.FileName == Path.GetFileName(external.StoredPath),
                "外部引用 file_name 应与路径一致");
            Expect(external.StoredPath.StartsWith(rootPath, StringComparison.OrdinalIgnoreCase),
                "外部引用绝对路径应指向夹具目录内的文件");
            Expect(File.Exists(external.StoredPath), "外部引用指向的夹具内文件应存在");
        }

        var ratings = media.Select(record => record.Rating).ToHashSet();
        Expect(ratings.SetEquals([0, 1, 2, 3, 4, 5]),
            $"评分应覆盖 0–5，实际为 {string.Join(",", ratings.OrderBy(value => value))}");

        // 标签与分组：≥2 个分组、含空分组、分组标签与未分组标签并存。
        Expect(snapshot.TagGroups.Count == 3, $"标签分组数应为 3，实际 {snapshot.TagGroups.Count}");
        Expect(snapshot.Tags.Count(tag => tag.GroupId is null) >= 1, "应存在未分组标签");

        var groupIdsWithTags = snapshot.Tags
            .Where(tag => tag.GroupId is not null)
            .Select(tag => tag.GroupId!.Value)
            .Distinct()
            .ToList();
        Expect(groupIdsWithTags.Count >= 2, "标签应分属至少 2 个不同分组");
        Expect(snapshot.TagGroups.Any(group => snapshot.Tags.All(tag => tag.GroupId != group.Id)),
            "应存在一个空标签分组");
        Expect(snapshot.MediaTags.Count >= 5, "媒体—标签关联数量过少");
        Expect(snapshot.MediaTags.GroupBy(link => link.TagId).Any(grouping => grouping.Count() >= 2),
            "应至少有一个标签同时分配给 2 个媒体");
        Expect(snapshot.MediaTags.GroupBy(link => link.MediaId).Any(grouping => grouping.Count() >= 2),
            "应至少有一个媒体带多个标签");

        // 进度标记：同一个视频多个不同进度，含空备注与非空备注。
        Expect(snapshot.Markers.Count >= 2, "进度标记数量不足");
        Expect(snapshot.Markers.GroupBy(marker => marker.MediaId).Any(grouping =>
                grouping.Select(marker => marker.PositionMs).Distinct().Count() >= 2
                && grouping.Any(marker => marker.Note.Length == 0)
                && grouping.Any(marker => marker.Note.Length > 0)),
            "应存在同一个视频的多个标记（不同进度、含空备注与非空备注）");

        // 元数据：视频有分辨率/时长/编码等，图片有宽高；至少一条空行语义。
        var videoWithFullMetadata = media
            .Where(record => record.Kind == 1 && record.Metadata is not null)
            .Any(record =>
            {
                var metadata = record.Metadata!;
                return metadata.Width is > 0
                    && metadata.Height is > 0
                    && metadata.DurationMs is > 0
                    && !string.IsNullOrWhiteSpace(metadata.VideoCodec)
                    && !string.IsNullOrWhiteSpace(metadata.AudioCodec)
                    && metadata.Bitrate is > 0
                    && metadata.FrameRate is > 0;
            });
        Expect(videoWithFullMetadata, "应至少有一个视频包含完整元数据（分辨率/时长/编码/码率/帧率）");

        var emptyMetadataRow = media
            .Where(record => record.Metadata is not null)
            .Any(record =>
            {
                var metadata = record.Metadata!;
                return metadata.Width is null
                    && metadata.Height is null
                    && metadata.DurationMs is null
                    && metadata.VideoCodec is null
                    && metadata.AudioCodec is null
                    && metadata.Bitrate is null
                    && metadata.FrameRate is null
                    && !string.IsNullOrWhiteSpace(metadata.ExtractedAt);
            });
        Expect(emptyMetadataRow, "应至少有一条「读到但无信息」的空元数据行（仅 extracted_at 非 NULL）");

        var imageMetadataComplete = media
            .Where(record => record.Kind == 0)
            .All(record => record.Metadata is { Width: > 0, Height: > 0 });
        Expect(imageMetadataComplete, "所有图片都应带有宽高元数据");

        // 缩略图：文件名、JPEG 魔数、与媒体 id 的对应关系。
        Expect(snapshot.Thumbnails.Count > 0, "未生成任何缩略图");
        Expect(snapshot.Thumbnails.All(thumbnail => thumbnail.IsJpeg), "存在非 JPEG 字节流的缩略图");
        Expect(snapshot.Thumbnails.All(thumbnail => media.Any(record => record.Id == thumbnail.MediaId)),
            "缩略图文件名中的 id 不对应任何媒体记录");
        Expect(snapshot.Thumbnails.All(thumbnail => thumbnail.FileName == $"{thumbnail.MediaId}.jpg"),
            "缩略图文件名应为 <media.id>.jpg");

        // 夹具体积与临时文件。
        var totalBytes = Directory.EnumerateFiles(rootPath, "*", SearchOption.AllDirectories)
            .Sum(path => new FileInfo(path).Length);
        Expect(totalBytes <= 2 * 1024 * 1024,
            $"夹具总大小应控制在 2 MB 内，实际 {totalBytes} 字节");

        var staleTempFiles = Directory.EnumerateFiles(
                Path.Combine(rootPath, ".frameshelf"),
                "*.tmp",
                SearchOption.AllDirectories)
            .ToList();
        Expect(staleTempFiles.Count == 0,
            "夹具 .frameshelf 中残留临时文件：" + string.Join(", ", staleTempFiles));

        if (!usedFfmpeg)
        {
            Console.Error.WriteLine("提示：本次视频源来自内嵌回退样本（ffmpeg 不可用或失败）。");
        }

        if (errors.Count > 0)
        {
            throw new InvalidOperationException(
                "夹具自检失败：" + Environment.NewLine + " - " + string.Join(Environment.NewLine + " - ", errors));
        }
    }

    private static async Task<bool> TryGenerateVideosWithFfmpegAsync(string clipPath, string shortClipPath)
    {
        var clipOk = await TryGenerateVideoAsync(clipPath, durationSeconds: 2, width: 160, height: 120, frameRate: 10);
        var shortOk = await TryGenerateVideoAsync(shortClipPath, durationSeconds: 1, width: 128, height: 96, frameRate: 10);
        return clipOk && shortOk;
    }

    private static async Task<bool> TryGenerateVideoAsync(
        string outputPath,
        int durationSeconds,
        int width,
        int height,
        int frameRate)
    {
        TryDeleteFile(outputPath);

        var duration = durationSeconds.ToString(CultureInfo.InvariantCulture);
        var size = $"{width.ToString(CultureInfo.InvariantCulture)}x{height.ToString(CultureInfo.InvariantCulture)}";
        var rate = frameRate.ToString(CultureInfo.InvariantCulture);

        var startInfo = new ProcessStartInfo("ffmpeg")
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true
        };

        foreach (var argument in new[]
                 {
                     "-y", "-hide_banner", "-loglevel", "error",
                     "-f", "lavfi", "-i", $"testsrc=duration={duration}:size={size}:rate={rate}",
                     "-f", "lavfi", "-i", "anullsrc=channel_layout=mono:sample_rate=8000",
                     "-t", duration,
                     "-c:v", "libx264", "-preset", "veryfast", "-crf", "35", "-pix_fmt", "yuv420p",
                     "-c:a", "aac", "-b:a", "24k",
                     "-shortest", "-movflags", "+faststart",
                     outputPath
                 })
        {
            startInfo.ArgumentList.Add(argument);
        }

        try
        {
            using var process = new Process { StartInfo = startInfo };

            if (!process.Start())
            {
                return false;
            }

            var stdout = process.StandardOutput.ReadToEndAsync();
            var stderr = process.StandardError.ReadToEndAsync();

            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(90));

            try
            {
                await process.WaitForExitAsync(timeout.Token);
            }
            catch (OperationCanceledException)
            {
                try
                {
                    if (!process.HasExited)
                    {
                        process.Kill(entireProcessTree: true);
                    }
                }
                catch
                {
                    // 忽略清理失败。
                }

                return false;
            }

            await stdout;
            var errorText = await stderr;

            if (process.ExitCode == 0 && File.Exists(outputPath) && new FileInfo(outputPath).Length > 0)
            {
                return true;
            }

            if (!string.IsNullOrWhiteSpace(errorText))
            {
                Console.Error.WriteLine("ffmpeg 生成视频失败：" + errorText.Trim());
            }

            return false;
        }
        catch (Exception exception) when (
            exception is System.ComponentModel.Win32Exception
            or InvalidOperationException
            or FileNotFoundException
            or PlatformNotSupportedException)
        {
            // PATH 中没有 ffmpeg。
            return false;
        }
        finally
        {
            if (!File.Exists(outputPath) || new FileInfo(outputPath).Length == 0)
            {
                TryDeleteFile(outputPath);
            }
        }
    }

    private static void WriteImage(
        string path,
        SKEncodedImageFormat format,
        int width,
        int height,
        int quality,
        SKColor background,
        SKColor accent)
    {
        using var bitmap = new SKBitmap(width, height);
        using var canvas = new SKCanvas(bitmap);
        canvas.Clear(background);

        using var paint = new SKPaint { IsAntialias = true, Color = accent };
        canvas.DrawRect(new SKRect(width * 0.10f, height * 0.12f, width * 0.62f, height * 0.62f), paint);

        paint.Color = new SKColor(
            (byte)(accent.Red / 2 + background.Red / 2),
            (byte)(accent.Green / 2 + background.Green / 2),
            (byte)(accent.Blue / 2 + background.Blue / 2));
        canvas.DrawCircle(width * 0.74f, height * 0.68f, Math.Min(width, height) * 0.18f, paint);

        paint.Color = new SKColor(250, 250, 250);
        canvas.DrawRect(new SKRect(width * 0.08f, height * 0.78f, width * 0.92f, height * 0.80f), paint);

        using var image = SKImage.FromBitmap(bitmap);
        using var data = image.Encode(format, quality);

        if (data is null)
        {
            throw new InvalidOperationException($"无法编码图片：{path}");
        }

        using var stream = File.Create(path);
        data.SaveTo(stream);
    }

    private static SqliteConnection OpenConnection(string databasePath)
    {
        var builder = new SqliteConnectionStringBuilder
        {
            DataSource = databasePath,
            Mode = SqliteOpenMode.ReadWriteCreate,
            Pooling = false,
            DefaultTimeout = 5
        };

        var connection = new SqliteConnection(builder.ToString());
        connection.Open();
        return connection;
    }

    /// <summary>
    /// 对已关闭全部写入连接的 SQLite 数据库执行 WAL checkpoint(TRUNCATE)，
    /// 并在确认 checkpoint 无残留后移走 0 字节的 -wal / -shm 文件。
    /// </summary>
    private static void CheckpointAndRemoveWal(string databasePath)
    {
        var busy = 0;

        using (var connection = OpenConnection(databasePath))
        using (var command = connection.CreateCommand())
        {
            command.CommandText = "PRAGMA wal_checkpoint(TRUNCATE);";
            using var reader = command.ExecuteReader();

            if (reader.Read() && !reader.IsDBNull(0))
            {
                busy = reader.GetInt32(0);
            }
        }

        if (busy != 0)
        {
            throw new InvalidOperationException($"WAL checkpoint 未完成（busy={busy}）：{databasePath}");
        }

        TryDeleteFile(databasePath + "-wal");
        TryDeleteFile(databasePath + "-shm");
    }

    private static void CopyDirectoryContents(string sourceDirectory, string destinationDirectory)
    {
        Directory.CreateDirectory(destinationDirectory);

        foreach (var directory in Directory.GetDirectories(sourceDirectory))
        {
            var target = Path.Combine(destinationDirectory, Path.GetFileName(directory));
            CopyDirectoryContents(directory, target);
        }

        foreach (var file in Directory.GetFiles(sourceDirectory))
        {
            var target = Path.Combine(destinationDirectory, Path.GetFileName(file));
            File.Copy(file, target, overwrite: true);
            File.SetLastWriteTimeUtc(target, File.GetLastWriteTimeUtc(file));
        }
    }

    private static void SetHiddenBestEffort(string directoryPath)
    {
        try
        {
            var attributes = File.GetAttributes(directoryPath);
            File.SetAttributes(directoryPath, attributes | FileAttributes.Hidden);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // 隐藏属性只是尽力而为。
        }
    }

    private static string FormatTimestamp(DateTimeOffset value) =>
        value.ToUniversalTime().ToString("O", CultureInfo.InvariantCulture);

    private static void TryDeleteFile(string path)
    {
        try
        {
            if (File.Exists(path))
            {
                File.SetAttributes(path, FileAttributes.Normal);
                File.Delete(path);
            }
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // 忽略临时文件清理失败。
        }
    }

    private static void TryDeleteDirectory(string path)
    {
        for (var attempt = 0; attempt < 5; attempt++)
        {
            try
            {
                if (Directory.Exists(path))
                {
                    Directory.Delete(path, recursive: true);
                }

                return;
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                Thread.Sleep(100);
            }
        }
    }

    private sealed class FixtureSettings : IAppSettingsService
    {
        public AppSettings Current { get; } = new()
        {
            // 0 表示不限制缩略图缓存，避免后台清理影响夹具。
            ThumbnailCacheLimitBytes = 0
        };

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

    private sealed class ManifestDocument
    {
        public string Generator { get; set; } = "legacy/wpf/tests/FrameShelf.FixtureGen";

        public int ManifestVersion { get; set; } = 1;

        public LibrarySnapshot Library { get; set; } = new();

        public List<MediaSnapshot> Media { get; set; } = [];

        public List<TagGroupSnapshot> TagGroups { get; set; } = [];

        public List<TagSnapshot> Tags { get; set; } = [];

        public List<MediaTagSnapshot> MediaTags { get; set; } = [];

        public List<MarkerSnapshot> Markers { get; set; } = [];

        public List<ThumbnailSnapshot> Thumbnails { get; set; } = [];
    }

    private sealed class LibrarySnapshot
    {
        public int FormatVersion { get; set; }

        public string Name { get; set; } = string.Empty;

        public string CreatedAt { get; set; } = string.Empty;

        public int SchemaVersion { get; set; }

        public Dictionary<string, string> LibraryInfo { get; set; } = [];

        public string FolderSortMode { get; set; } = string.Empty;

        public List<FolderOrderEntry> FolderOrder { get; set; } = [];

        public Dictionary<string, int> RowCounts { get; set; } = [];

        public List<string> PhysicalFolders { get; set; } = [];
    }

    private sealed class FolderOrderEntry
    {
        public string Folder { get; set; } = string.Empty;

        public int Position { get; set; }
    }

    private sealed class MediaSnapshot
    {
        public long Id { get; set; }

        public int LocationKind { get; set; }

        public string StoredPath { get; set; } = string.Empty;

        public string Folder { get; set; } = string.Empty;

        public string FileName { get; set; } = string.Empty;

        public int Kind { get; set; }

        public long SizeBytes { get; set; }

        public string ModifiedAt { get; set; } = string.Empty;

        public string ImportedAt { get; set; } = string.Empty;

        public int Rating { get; set; }

        public MetadataSnapshot? Metadata { get; set; }
    }

    private sealed class MetadataSnapshot
    {
        public int? Width { get; set; }

        public int? Height { get; set; }

        public long? DurationMs { get; set; }

        public string? VideoCodec { get; set; }

        public string? AudioCodec { get; set; }

        public long? Bitrate { get; set; }

        public double? FrameRate { get; set; }

        public string ExtractedAt { get; set; } = string.Empty;
    }

    private sealed class TagGroupSnapshot
    {
        public long Id { get; set; }

        public string Name { get; set; } = string.Empty;
    }

    private sealed class TagSnapshot
    {
        public long Id { get; set; }

        public string Name { get; set; } = string.Empty;

        public long? GroupId { get; set; }

        public int MediaCount { get; set; }
    }

    private sealed class MediaTagSnapshot
    {
        public long MediaId { get; set; }

        public long TagId { get; set; }
    }

    private sealed class MarkerSnapshot
    {
        public long Id { get; set; }

        public long MediaId { get; set; }

        public long PositionMs { get; set; }

        public string Note { get; set; } = string.Empty;

        public string CreatedAt { get; set; } = string.Empty;
    }

    private sealed class ThumbnailSnapshot
    {
        public long MediaId { get; set; }

        public string FileName { get; set; } = string.Empty;

        public long SizeBytes { get; set; }

        public string Sha256 { get; set; } = string.Empty;

        public bool IsJpeg { get; set; }
    }
}
