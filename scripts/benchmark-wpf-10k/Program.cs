using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using FrameShelf.App.Models;
using FrameShelf.App.Services;
using FrameShelf.App.ViewModels;

internal static class Program
{
    private const string Timestamp = "2026-01-01T00:00:00.0000000+00:00";

    [STAThread]
    private static async Task<int> Main(string[] args)
    {
        var count = 10000;
        if (args.Length > 0 && int.TryParse(args[0], NumberStyles.Integer, CultureInfo.InvariantCulture, out var parsed) && parsed >= 100)
        {
            count = parsed;
        }
        var videoCount = count / 5;
        var folderCount = Math.Clamp(count, 50, 120) / 2;
        var root = Path.Combine(Path.GetTempPath(), "FrameShelfWpfBench-" + Guid.NewGuid().ToString("N"));
        try
        {
            var timestamp = DateTimeOffset.Parse(Timestamp, CultureInfo.InvariantCulture);
            var service = new LibraryService();

            var watch = Stopwatch.StartNew();
            var library = await service.CreateAsync(root, "BenchLibrary").ConfigureAwait(false);
            using (var initial = await service.OpenStoreAsync(library).ConfigureAwait(false))
            {
            }
            var createMs = watch.Elapsed.TotalMilliseconds;

            var records = new List<MediaRecord>(count);
            for (var index = 0; index < count; index++)
            {
                var folderIndex = index % folderCount;
                var folder = $"\u5206\u7c7b{folderIndex % 10}\\\u5b50\u76ee\u5f55{folderIndex}";
                var kind = index % 5 == 0 ? MediaKind.Video : MediaKind.Image;
                var extension = kind == MediaKind.Video ? "mp4" : "jpg";
                var fileName = string.Create(CultureInfo.InvariantCulture, $"media_{index:D6}.{extension}");
                var storedPath = $"{folder}\\{fileName}";
                records.Add(new MediaRecord
                {
                    LocationKind = MediaLocationKind.Library,
                    StoredPath = storedPath,
                    Folder = folder,
                    FileName = fileName,
                    Kind = kind,
                    SizeBytes = 1024 + (index % 997),
                    LastWriteTime = timestamp,
                    ImportedAt = timestamp,
                    Rating = index % 6
                });
            }

            var store = await service.OpenStoreAsync(library).ConfigureAwait(false);
            var videoIds = new List<long>(videoCount);
            watch.Restart();
            for (var offset = 0; offset < count; offset += 1000)
            {
                var length = Math.Min(1000, count - offset);
                var chunk = records.GetRange(offset, length);
                var inserted = await store.AddMediaAsync(chunk).ConfigureAwait(false);
                foreach (var record in inserted)
                {
                    if (record.Kind == MediaKind.Video)
                    {
                        videoIds.Add(record.Id);
                    }
                }
            }
            for (var position = 0; position < videoIds.Count; position++)
            {
                var durationMs = ((position % 400) + 1) * 1000L;
                var metadata = new MediaMetadata
                {
                    Width = 1920,
                    Height = 1080,
                    Duration = TimeSpan.FromMilliseconds(durationMs),
                    VideoCodec = "AVC",
                    AudioCodec = "AAC",
                    Bitrate = 4_000_000,
                    FrameRate = 30.0,
                    ExtractedAt = timestamp
                };
                await store.SaveMetadataAsync(videoIds[position], metadata).ConfigureAwait(false);
            }
            var seedMs = watch.Elapsed.TotalMilliseconds;
            var seededVideos = videoIds.Count;
            store.Dispose();

            watch.Restart();
            var reopened = await service.OpenAsync(root).ConfigureAwait(false);
            using var reopenedStore = await service.OpenStoreAsync(reopened).ConfigureAwait(false);
            var reopenMs = watch.Elapsed.TotalMilliseconds;

            watch.Restart();
            var all = await reopenedStore.QueryMediaAsync(new MediaQuery()).ConfigureAwait(false);
            var queryAllMs = watch.Elapsed.TotalMilliseconds;
            if (all.Count != count)
            {
                throw new InvalidOperationException($"query_all returned {all.Count}, expected {count}");
            }

            var folderQuery = new MediaQuery
            {
                LocationKind = MediaLocationKind.Library,
                Folder = "\u5206\u7c7b0\\\u5b50\u76ee\u5f550",
                IncludeSubfolders = false
            };
            watch.Restart();
            var folderItems = await reopenedStore.QueryMediaAsync(folderQuery).ConfigureAwait(false);
            var queryFolderMs = watch.Elapsed.TotalMilliseconds;
            if (folderItems.Count == 0)
            {
                throw new InvalidOperationException("query_folder returned no items");
            }

            var searchQuery = new MediaQuery { SearchText = "media_00004" };
            watch.Restart();
            var searchItems = await reopenedStore.QueryMediaAsync(searchQuery).ConfigureAwait(false);
            var searchMs = watch.Elapsed.TotalMilliseconds;
            if (searchItems.Count == 0)
            {
                throw new InvalidOperationException("search returned no items");
            }

            var durationQuery = new MediaQuery
            {
                SortField = MediaSortField.Duration,
                SortDirection = SortDirection.Descending
            };
            watch.Restart();
            var sorted = await reopenedStore.QueryMediaAsync(durationQuery).ConfigureAwait(false);
            var sortDurationMs = watch.Elapsed.TotalMilliseconds;
            if (sorted.Count != count)
            {
                throw new InvalidOperationException("duration sort returned wrong count");
            }

            watch.Restart();
            var folders = await reopenedStore.GetFoldersAsync().ConfigureAwait(false);
            var foldersMs = watch.Elapsed.TotalMilliseconds;
            if (folders.Count == 0)
            {
                throw new InvalidOperationException("get_folders returned no items");
            }

            watch.Restart();
            var durations = await reopenedStore.QueryVideoDurationsAsync(new MediaQuery()).ConfigureAwait(false);
            var videoDurationsMs = watch.Elapsed.TotalMilliseconds;
            if (durations.Count != seededVideos)
            {
                throw new InvalidOperationException($"video durations returned {durations.Count}, expected {seededVideos}");
            }

            watch.Restart();
            var groups = DuplicateScanRules.Regroup(durations, 1000, false, out _);
            var duplicateRegroupMs = watch.Elapsed.TotalMilliseconds;

            var result = new Dictionary<string, object>
            {
                ["media_count"] = count,
                ["video_count"] = seededVideos,
                ["create_ms"] = Math.Round(createMs, 2),
                ["seed_ms"] = Math.Round(seedMs, 2),
                ["reopen_ms"] = Math.Round(reopenMs, 2),
                ["query_all_ms"] = Math.Round(queryAllMs, 2),
                ["query_folder_ms"] = Math.Round(queryFolderMs, 2),
                ["search_ms"] = Math.Round(searchMs, 2),
                ["sort_duration_desc_ms"] = Math.Round(sortDurationMs, 2),
                ["folders_ms"] = Math.Round(foldersMs, 2),
                ["video_durations_ms"] = Math.Round(videoDurationsMs, 2),
                ["duplicate_regroup_ms"] = Math.Round(duplicateRegroupMs, 2),
                ["duplicate_groups"] = groups.Count
            };
            Console.WriteLine(JsonSerializer.Serialize(result));
            return 0;
        }
        finally
        {
            TryDeleteDirectory(root);
        }
    }

    private static void TryDeleteDirectory(string path)
    {
        try
        {
            if (!Directory.Exists(path))
            {
                return;
            }
            foreach (var file in Directory.EnumerateFiles(path, "*", SearchOption.AllDirectories))
            {
                File.SetAttributes(file, FileAttributes.Normal);
            }
            foreach (var directory in Directory.EnumerateDirectories(path, "*", SearchOption.AllDirectories))
            {
                File.SetAttributes(directory, FileAttributes.Normal);
            }
            Directory.Delete(path, recursive: true);
        }
        catch
        {
            // Best-effort cleanup of the temporary benchmark library.
        }
    }
}
