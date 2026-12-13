using System.Globalization;
using System.IO;
using FrameShelf.App.Models;
using Microsoft.Data.Sqlite;

namespace FrameShelf.App.Services;

/// <summary>
/// SQLite implementation of <see cref="ILibraryStore"/>. Every operation uses its own pooled-disabled
/// connection, so the store can be shared by the UI thread and background import tasks.
/// </summary>
public sealed class SqliteLibraryStore : ILibraryStore
{
    private const int MaxParametersPerStatement = 900;

    /// <summary>Key of the folder sort mode inside <c>library_info</c>.</summary>
    private const string FolderSortModeKey = "folder_sort_mode";

    private const string ManualFolderSortValue = "manual";
    private const string NameFolderSortValue = "name";

    private const string MediaColumns =
        "id, location_kind, path, folder, file_name, kind, size_bytes, modified_at, imported_at, rating";

    /// <summary>The metadata row of a media item; joined when a query needs the duration.</summary>
    private const string MetadataJoin =
        " LEFT JOIN media_metadata ON media_metadata.media_id = media.id";

    private const string CreateSchemaSql = """
        CREATE TABLE IF NOT EXISTS library_info (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS media (
            id            INTEGER PRIMARY KEY AUTOINCREMENT,
            location_kind INTEGER NOT NULL CHECK (location_kind IN (0, 1)),
            path          TEXT NOT NULL COLLATE NOCASE,
            folder        TEXT NOT NULL COLLATE NOCASE,
            file_name     TEXT NOT NULL,
            kind          INTEGER NOT NULL CHECK (kind IN (0, 1)),
            size_bytes    INTEGER NOT NULL,
            modified_at   TEXT NOT NULL,
            imported_at   TEXT NOT NULL,
            rating        INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
            UNIQUE (location_kind, path)
        );
        CREATE TABLE IF NOT EXISTS media_metadata (
            media_id     INTEGER PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE,
            width        INTEGER,
            height       INTEGER,
            duration_ms  INTEGER,
            video_codec  TEXT,
            audio_codec  TEXT,
            bitrate      INTEGER,
            frame_rate   REAL,
            extracted_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS tag_groups (
            id   INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE
        );
        CREATE TABLE IF NOT EXISTS tags (
            id       INTEGER PRIMARY KEY AUTOINCREMENT,
            name     TEXT NOT NULL UNIQUE COLLATE NOCASE,
            group_id INTEGER REFERENCES tag_groups(id) ON DELETE SET NULL
        );
        CREATE TABLE IF NOT EXISTS media_tags (
            media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
            tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
            PRIMARY KEY (media_id, tag_id)
        );
        CREATE TABLE IF NOT EXISTS media_markers (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            media_id    INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
            position_ms INTEGER NOT NULL CHECK (position_ms >= 0),
            note        TEXT NOT NULL DEFAULT '',
            created_at  TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS folder_order (
            folder   TEXT PRIMARY KEY COLLATE NOCASE,
            position INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_media_folder ON media(location_kind, folder);
        CREATE INDEX IF NOT EXISTS ix_media_rating ON media(rating);
        CREATE INDEX IF NOT EXISTS ix_media_kind ON media(kind);
        CREATE INDEX IF NOT EXISTS ix_media_tags_tag ON media_tags(tag_id);
        CREATE INDEX IF NOT EXISTS ix_media_markers_media ON media_markers(media_id, position_ms);
        """;

    private static readonly IReadOnlyDictionary<MediaSortField, string> SortColumns =
        new Dictionary<MediaSortField, string>
        {
            [MediaSortField.FileName] = "file_name",
            [MediaSortField.Size] = "size_bytes",
            // Only videos have a meaningful length: images count as zero even when their metadata
            // row carries a duration, and so do videos whose metadata is missing or has none.
            [MediaSortField.Duration] =
                "CASE WHEN kind = 0 THEN 0 ELSE COALESCE(media_metadata.duration_ms, 0) END",
            [MediaSortField.LastWriteTime] = "modified_at",
            [MediaSortField.Rating] = "rating",
            [MediaSortField.ImportedAt] = "imported_at"
        };

    private readonly SemaphoreSlim _initializeLock = new(1, 1);
    private readonly BackgroundWork _work = new();
    private bool _initialized;
    private bool _disposed;

    /// <summary>Creates a store for the given library database.</summary>
    public SqliteLibraryStore(Library library)
    {
        Library = library ?? throw new ArgumentNullException(nameof(library));
    }

    /// <inheritdoc />
    public Library Library { get; }

    /// <inheritdoc />
    public async Task InitializeAsync(CancellationToken cancellationToken = default)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        await _initializeLock.WaitAsync(cancellationToken).ConfigureAwait(false);

        try
        {
            if (_initialized)
            {
                return;
            }

            await _work.RunAsync(InitializeCoreAsync, cancellationToken).ConfigureAwait(false);
            _initialized = true;
        }
        finally
        {
            _initializeLock.Release();
        }
    }

    private async Task InitializeCoreAsync(CancellationToken cancellationToken)
    {
        Directory.CreateDirectory(Library.DataDirectory);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        using (var pragma = connection.CreateCommand())
        {
            pragma.CommandText = "PRAGMA journal_mode = WAL;";
            await pragma.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false);
        }

        using (var schema = connection.CreateCommand())
        {
            schema.CommandText = CreateSchemaSql;
            await schema.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        await EnsureTagGroupColumnAsync(connection, cancellationToken).ConfigureAwait(false);

        string? versionText;

        using (var select = connection.CreateCommand())
        {
            select.CommandText = "SELECT value FROM library_info WHERE key = 'schema_version';";
            versionText = await select.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false) as string;
        }

        if (versionText is null)
        {
            using var insert = connection.CreateCommand();
            insert.CommandText =
                "INSERT INTO library_info (key, value) VALUES ('schema_version', @version);";
            insert.Parameters.AddWithValue(
                "@version",
                Library.CurrentFormatVersion.ToString(CultureInfo.InvariantCulture));
            await insert.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
            return;
        }

        if (!int.TryParse(versionText, NumberStyles.Integer, CultureInfo.InvariantCulture, out var version))
        {
            throw new InvalidOperationException("该资源库的格式版本不受支持。");
        }

        if (version > Library.CurrentFormatVersion)
        {
            throw new InvalidOperationException("该资源库由更新版本的 FrameShelf 创建，无法打开。");
        }

        if (version < Library.CurrentFormatVersion)
        {
            throw new InvalidOperationException("该资源库的格式版本不受支持。");
        }
    }

    /// <summary>
    /// Adds the <c>tags.group_id</c> column to libraries created before tag groups existed. The
    /// tables themselves are created by <see cref="CreateSchemaSql"/>; only the new column has to be
    /// added to an existing <c>tags</c> table, so the schema version is not raised and the library
    /// stays readable by older builds (they simply ignore the column).
    /// </summary>
    private static async Task EnsureTagGroupColumnAsync(
        SqliteConnection connection,
        CancellationToken cancellationToken)
    {
        var hasColumn = false;

        using (var info = connection.CreateCommand())
        {
            info.CommandText = "PRAGMA table_info(tags);";

            await using var reader = await info.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

            while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
            {
                if (string.Equals(reader.GetString(1), "group_id", StringComparison.OrdinalIgnoreCase))
                {
                    hasColumn = true;
                    break;
                }
            }
        }

        if (hasColumn)
        {
            return;
        }

        // SQLite allows a REFERENCES clause on ADD COLUMN as long as the new column defaults to
        // NULL, which it does here.
        using var alter = connection.CreateCommand();
        alter.CommandText =
            "ALTER TABLE tags ADD COLUMN group_id INTEGER REFERENCES tag_groups(id) ON DELETE SET NULL;";
        await alter.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<MediaRecord>> QueryMediaAsync(
        MediaQuery query,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => QueryMediaCoreAsync(query, token), cancellationToken);

    private async Task<IReadOnlyList<MediaRecord>> QueryMediaCoreAsync(
        MediaQuery query,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(query);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();

        var where = BuildFilter(query, command);

        if (query.SortField == MediaSortField.Random)
        {
            // The database cannot shuffle with a seed, so the rows come back in a stable order and
            // the permutation is applied below: the same seed has to keep the cards in place when
            // the list is reloaded for a reason other than a new shuffle.
            command.CommandText = $"SELECT {MediaColumns} FROM media {where} ORDER BY media.id ASC;";
        }
        else
        {
            var sortColumn = SortColumns[query.SortField];
            var direction = query.SortDirection == SortDirection.Descending ? "DESC" : "ASC";
            var join = query.SortField == MediaSortField.Duration ? MetadataJoin : string.Empty;

            command.CommandText =
                $"SELECT {MediaColumns} FROM media{join} {where} " +
                $"ORDER BY {sortColumn} {direction}, file_name ASC, id ASC;";
        }

        var records = new List<MediaRecord>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            records.Add(ReadMediaRecord(reader));
        }

        if (query.SortField == MediaSortField.Random)
        {
            // Reversing a shuffle is another shuffle, so the direction does not apply here.
            Shuffle(records, query.RandomSeed);
        }

        return records;
    }

    /// <summary>Shuffles in place with Fisher-Yates; the same seed always gives the same order.</summary>
    private static void Shuffle(IList<MediaRecord> records, int seed)
    {
        var random = new Random(seed);

        for (var index = records.Count - 1; index > 0; index--)
        {
            var other = random.Next(index + 1);
            (records[index], records[other]) = (records[other], records[index]);
        }
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<MediaRecord>> QueryVideosWithoutMetadataAsync(
        MediaQuery scope,
        long afterId,
        int limit,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(
            token => QueryVideosWithoutMetadataCoreAsync(scope, afterId, limit, token),
            cancellationToken);

    private async Task<IReadOnlyList<MediaRecord>> QueryVideosWithoutMetadataCoreAsync(
        MediaQuery scope,
        long afterId,
        int limit,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(scope);
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(limit);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();

        var where = BuildFilter(scope, command);

        // "Never analysed" is a missing row: the analysis writes a row even when MediaInfo found
        // nothing usable, so a file is read at most once instead of on every start.
        command.Parameters.AddWithValue("@videoKind", (int)MediaKind.Video);
        command.Parameters.AddWithValue("@afterId", afterId);
        command.Parameters.AddWithValue("@limit", limit);

        command.CommandText =
            $"SELECT {MediaColumns} FROM media{MetadataJoin} " +
            (where.Length == 0 ? "WHERE " : where + " AND ") +
            $"media.kind = @videoKind AND media_metadata.media_id IS NULL AND media.id > @afterId " +
            "ORDER BY media.id ASC LIMIT @limit;";

        var records = new List<MediaRecord>();
        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            records.Add(ReadMediaRecord(reader));
        }

        return records;
    }

    /// <inheritdoc />
    public Task<int> CountVideosWithoutMetadataAsync(
        MediaQuery scope,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => CountVideosWithoutMetadataCoreAsync(scope, token), cancellationToken);

    /// <inheritdoc />
    public Task<IReadOnlyList<VideoDurationEntry>> QueryVideoDurationsAsync(
        MediaQuery scope,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => QueryVideoDurationsCoreAsync(scope, token), cancellationToken);

    private async Task<int> CountVideosWithoutMetadataCoreAsync(
        MediaQuery scope,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(scope);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();

        var where = BuildFilter(scope, command);
        command.Parameters.AddWithValue("@videoKind", (int)MediaKind.Video);

        command.CommandText =
            $"SELECT COUNT(*) FROM media{MetadataJoin} " +
            (where.Length == 0 ? "WHERE " : where + " AND ") +
            "media.kind = @videoKind AND media_metadata.media_id IS NULL;";

        var result = await command.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false);
        return Convert.ToInt32(result, CultureInfo.InvariantCulture);
    }

    private async Task<IReadOnlyList<VideoDurationEntry>> QueryVideoDurationsCoreAsync(
        MediaQuery scope,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(scope);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();

        var where = BuildFilter(scope, command);
        command.Parameters.AddWithValue("@videoKind", (int)MediaKind.Video);

        // Videos without a metadata row come back with a duration of zero; the duplicate scan counts
        // them as unreadable instead of reading the files here.
        command.CommandText =
            $"SELECT {MediaColumns}, " +
            "COALESCE(media_metadata.duration_ms, 0), media_metadata.width, media_metadata.height " +
            $"FROM media{MetadataJoin} " +
            (where.Length == 0 ? "WHERE " : where + " AND ") +
            "media.kind = @videoKind " +
            "ORDER BY COALESCE(media_metadata.duration_ms, 0) ASC, media.file_name COLLATE NOCASE ASC;";

        var entries = new List<VideoDurationEntry>();
        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            entries.Add(new VideoDurationEntry
            {
                Record = ReadMediaRecord(reader),
                DurationMs = reader.GetInt64(10),
                Width = reader.IsDBNull(11) ? null : reader.GetInt32(11),
                Height = reader.IsDBNull(12) ? null : reader.GetInt32(12)
            });
        }

        return entries;
    }

    /// <inheritdoc />
    public Task<int> CountMediaAsync(MediaQuery query, CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => CountMediaCoreAsync(query, token), cancellationToken);

    private async Task<int> CountMediaCoreAsync(MediaQuery query, CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(query);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();

        var where = BuildFilter(query, command);
        command.CommandText = $"SELECT COUNT(*) FROM media {where};";

        var result = await command.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false);
        return Convert.ToInt32(result, CultureInfo.InvariantCulture);
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<MediaRecord>> AddMediaAsync(
        IReadOnlyList<MediaRecord> records,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => AddMediaCoreAsync(records, token), cancellationToken);

    private async Task<IReadOnlyList<MediaRecord>> AddMediaCoreAsync(
        IReadOnlyList<MediaRecord> records,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(records);
        ObjectDisposedException.ThrowIf(_disposed, this);

        if (records.Count == 0)
        {
            return [];
        }

        var inserted = new List<MediaRecord>(records.Count);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        using var insert = connection.CreateCommand();
        insert.Transaction = transaction;
        insert.CommandText = """
            INSERT INTO media (location_kind, path, folder, file_name, kind, size_bytes, modified_at, imported_at, rating)
            VALUES (@locationKind, @path, @folder, @fileName, @kind, @sizeBytes, @modifiedAt, @importedAt, @rating)
            ON CONFLICT(location_kind, path) DO NOTHING;
            """;

        var kindParameter = insert.Parameters.Add("@locationKind", SqliteType.Integer);
        var pathParameter = insert.Parameters.Add("@path", SqliteType.Text);
        var folderParameter = insert.Parameters.Add("@folder", SqliteType.Text);
        var fileNameParameter = insert.Parameters.Add("@fileName", SqliteType.Text);
        var mediaKindParameter = insert.Parameters.Add("@kind", SqliteType.Integer);
        var sizeParameter = insert.Parameters.Add("@sizeBytes", SqliteType.Integer);
        var modifiedParameter = insert.Parameters.Add("@modifiedAt", SqliteType.Text);
        var importedParameter = insert.Parameters.Add("@importedAt", SqliteType.Text);
        var ratingParameter = insert.Parameters.Add("@rating", SqliteType.Integer);

        using var lastRowId = connection.CreateCommand();
        lastRowId.Transaction = transaction;
        lastRowId.CommandText = "SELECT last_insert_rowid();";

        foreach (var record in records)
        {
            cancellationToken.ThrowIfCancellationRequested();

            var importedAt = record.ImportedAt == default ? DateTimeOffset.UtcNow : record.ImportedAt;

            kindParameter.Value = (int)record.LocationKind;
            pathParameter.Value = record.StoredPath;
            folderParameter.Value = record.Folder;
            fileNameParameter.Value = record.FileName;
            mediaKindParameter.Value = (int)record.Kind;
            sizeParameter.Value = record.SizeBytes;
            modifiedParameter.Value = FormatTimestamp(record.LastWriteTime);
            importedParameter.Value = FormatTimestamp(importedAt);
            ratingParameter.Value = record.Rating;

            var affected = await insert.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);

            if (affected == 0)
            {
                continue;
            }

            var id = Convert.ToInt64(
                await lastRowId.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            inserted.Add(new MediaRecord
            {
                Id = id,
                LocationKind = record.LocationKind,
                StoredPath = record.StoredPath,
                Folder = record.Folder,
                FileName = record.FileName,
                Kind = record.Kind,
                SizeBytes = record.SizeBytes,
                LastWriteTime = record.LastWriteTime,
                ImportedAt = importedAt,
                Rating = record.Rating
            });
        }

        transaction.Commit();
        return inserted;
    }

    /// <inheritdoc />
    public Task RemoveMediaAsync(
        IReadOnlyList<long> mediaIds,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RemoveMediaCoreAsync(mediaIds, token), cancellationToken);

    private async Task RemoveMediaCoreAsync(
        IReadOnlyList<long> mediaIds,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(mediaIds);
        ObjectDisposedException.ThrowIf(_disposed, this);

        if (mediaIds.Count == 0)
        {
            return;
        }

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        foreach (var chunk in Chunk(mediaIds))
        {
            using var command = connection.CreateCommand();
            command.Transaction = transaction;

            var names = new string[chunk.Count];

            for (var i = 0; i < chunk.Count; i++)
            {
                names[i] = "@id" + i.ToString(CultureInfo.InvariantCulture);
                command.Parameters.AddWithValue(names[i], chunk[i]);
            }

            command.CommandText = $"DELETE FROM media WHERE id IN ({string.Join(", ", names)});";
            await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        transaction.Commit();
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<long>> RemoveMediaInFolderAsync(
        string folder,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RemoveMediaInFolderCoreAsync(folder, token), cancellationToken);

    private async Task<IReadOnlyList<long>> RemoveMediaInFolderCoreAsync(
        string folder,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(folder);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            DELETE FROM media
            WHERE location_kind = 0
              AND (folder = @folder OR folder LIKE @folderPrefix ESCAPE '\')
            RETURNING id;
            """;
        command.Parameters.AddWithValue("@folder", folder);
        command.Parameters.AddWithValue("@folderPrefix", EscapeLike(folder + "\\") + "%");

        var removedIds = new List<long>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            removedIds.Add(reader.GetInt64(0));
        }

        return removedIds;
    }

    /// <inheritdoc />
    public Task UpdateFileStateAsync(
        long mediaId,
        long sizeBytes,
        DateTimeOffset lastWriteTime,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(
            token => UpdateFileStateCoreAsync(mediaId, sizeBytes, lastWriteTime, token),
            cancellationToken);

    private async Task UpdateFileStateCoreAsync(
        long mediaId,
        long sizeBytes,
        DateTimeOffset lastWriteTime,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText =
            "UPDATE media SET size_bytes = @sizeBytes, modified_at = @modifiedAt WHERE id = @id;";
        command.Parameters.AddWithValue("@sizeBytes", sizeBytes);
        command.Parameters.AddWithValue("@modifiedAt", FormatTimestamp(lastWriteTime));
        command.Parameters.AddWithValue("@id", mediaId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task MoveMediaAsync(
        long mediaId,
        string storedPath,
        string folder,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => MoveMediaCoreAsync(mediaId, storedPath, folder, token), cancellationToken);

    private async Task MoveMediaCoreAsync(
        long mediaId,
        string storedPath,
        string folder,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = "UPDATE media SET path = @path, folder = @folder WHERE id = @id;";
        command.Parameters.AddWithValue("@path", storedPath);
        command.Parameters.AddWithValue("@folder", folder);
        command.Parameters.AddWithValue("@id", mediaId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task RenameMediaAsync(
        long mediaId,
        string storedPath,
        string fileName,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RenameMediaCoreAsync(mediaId, storedPath, fileName, token), cancellationToken);

    private async Task RenameMediaCoreAsync(
        long mediaId,
        string storedPath,
        string fileName,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText =
            "UPDATE media SET path = @path, file_name = @fileName WHERE id = @id;";
        command.Parameters.AddWithValue("@path", storedPath);
        command.Parameters.AddWithValue("@fileName", fileName);
        command.Parameters.AddWithValue("@id", mediaId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task<int> RenameFolderAsync(
        string oldFolder,
        string newFolder,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RenameFolderCoreAsync(oldFolder, newFolder, token), cancellationToken);

    private async Task<int> RenameFolderCoreAsync(
        string oldFolder,
        string newFolder,
        CancellationToken cancellationToken)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(oldFolder);
        ArgumentException.ThrowIfNullOrWhiteSpace(newFolder);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();

        // Both the path and the folder of a library file start with the folder being renamed, so the
        // prefix is replaced for the folder itself and for every subfolder.
        command.CommandText = """
            UPDATE media
            SET path = @newFolder || substr(path, length(@oldFolder) + 1),
                folder = @newFolder || substr(folder, length(@oldFolder) + 1)
            WHERE location_kind = 0
              AND (folder = @oldFolder OR folder LIKE @folderPrefix ESCAPE '\');
            """;
        command.Parameters.AddWithValue("@oldFolder", oldFolder);
        command.Parameters.AddWithValue("@newFolder", newFolder);
        command.Parameters.AddWithValue("@folderPrefix", EscapeLike(oldFolder + "\\") + "%");

        return await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<FolderEntry>> GetFoldersAsync(CancellationToken cancellationToken = default) =>
        _work.RunAsync(GetFoldersCoreAsync, cancellationToken);

    private async Task<IReadOnlyList<FolderEntry>> GetFoldersCoreAsync(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            SELECT location_kind, folder, COUNT(*)
            FROM media
            GROUP BY location_kind, folder
            ORDER BY location_kind, folder;
            """;

        var folders = new List<FolderEntry>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            folders.Add(new FolderEntry(
                (MediaLocationKind)reader.GetInt32(0),
                reader.GetString(1),
                reader.GetInt32(2)));
        }

        return folders;
    }

    /// <inheritdoc />
    public Task<FolderOrderState> GetFolderOrderAsync(CancellationToken cancellationToken = default) =>
        _work.RunAsync(GetFolderOrderCoreAsync, cancellationToken);

    private async Task<FolderOrderState> GetFolderOrderCoreAsync(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        string? modeText;

        using (var mode = connection.CreateCommand())
        {
            mode.CommandText = "SELECT value FROM library_info WHERE key = @key;";
            mode.Parameters.AddWithValue("@key", FolderSortModeKey);
            modeText = await mode.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false) as string;
        }

        var folders = new List<string>();

        using (var order = connection.CreateCommand())
        {
            order.CommandText = "SELECT folder FROM folder_order ORDER BY position, folder;";

            await using var reader = await order.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

            while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
            {
                folders.Add(reader.GetString(0));
            }
        }

        var sortMode = string.Equals(modeText, ManualFolderSortValue, StringComparison.OrdinalIgnoreCase)
            ? FolderSortMode.Manual
            : FolderSortMode.Name;

        return new FolderOrderState(sortMode, folders);
    }

    /// <inheritdoc />
    public Task SaveFolderOrderAsync(
        FolderOrderState state,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => SaveFolderOrderCoreAsync(state, token), cancellationToken);

    private async Task SaveFolderOrderCoreAsync(
        FolderOrderState state,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(state);
        ObjectDisposedException.ThrowIf(_disposed, this);

        // The order is a list of folders; storing the same folder twice would break the primary key.
        var folders = new List<string>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        foreach (var folder in state.Folders ?? [])
        {
            var trimmed = (folder ?? string.Empty).Trim();

            if (trimmed.Length > 0 && seen.Add(trimmed))
            {
                folders.Add(trimmed);
            }
        }

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        using (var clear = connection.CreateCommand())
        {
            clear.Transaction = transaction;
            clear.CommandText = "DELETE FROM folder_order;";
            await clear.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        for (var index = 0; index < folders.Count; index++)
        {
            using var insert = connection.CreateCommand();
            insert.Transaction = transaction;
            insert.CommandText =
                "INSERT INTO folder_order (folder, position) VALUES (@folder, @position);";
            insert.Parameters.AddWithValue("@folder", folders[index]);
            insert.Parameters.AddWithValue("@position", index);
            await insert.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        using (var mode = connection.CreateCommand())
        {
            mode.Transaction = transaction;
            mode.CommandText = """
                INSERT INTO library_info (key, value) VALUES (@key, @value)
                ON CONFLICT(key) DO UPDATE SET value = excluded.value;
                """;
            mode.Parameters.AddWithValue("@key", FolderSortModeKey);
            mode.Parameters.AddWithValue(
                "@value",
                state.Mode == FolderSortMode.Manual ? ManualFolderSortValue : NameFolderSortValue);
            await mode.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        transaction.Commit();
    }

    /// <inheritdoc />
    public Task SetRatingAsync(
        IReadOnlyList<long> mediaIds,
        int rating,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => SetRatingCoreAsync(mediaIds, rating, token), cancellationToken);

    private async Task SetRatingCoreAsync(
        IReadOnlyList<long> mediaIds,
        int rating,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(mediaIds);

        if (rating is < 0 or > 5)
        {
            throw new ArgumentOutOfRangeException(nameof(rating), rating, "评分必须在 0 到 5 之间。");
        }

        ObjectDisposedException.ThrowIf(_disposed, this);

        if (mediaIds.Count == 0)
        {
            return;
        }

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        foreach (var chunk in Chunk(mediaIds))
        {
            using var command = connection.CreateCommand();
            command.Transaction = transaction;

            var names = new string[chunk.Count];

            for (var i = 0; i < chunk.Count; i++)
            {
                names[i] = "@id" + i.ToString(CultureInfo.InvariantCulture);
                command.Parameters.AddWithValue(names[i], chunk[i]);
            }

            command.Parameters.AddWithValue("@rating", rating);
            command.CommandText = $"UPDATE media SET rating = @rating WHERE id IN ({string.Join(", ", names)});";
            await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        transaction.Commit();
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<Tag>> GetTagsAsync(CancellationToken cancellationToken = default) =>
        _work.RunAsync(GetTagsCoreAsync, cancellationToken);

    private async Task<IReadOnlyList<Tag>> GetTagsCoreAsync(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            SELECT t.id, t.name, COUNT(mt.media_id), t.group_id
            FROM tags AS t
            LEFT JOIN media_tags AS mt ON mt.tag_id = t.id
            GROUP BY t.id, t.name, t.group_id
            ORDER BY t.name;
            """;

        var tags = new List<Tag>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            tags.Add(new Tag(
                reader.GetInt64(0),
                reader.GetString(1),
                reader.GetInt32(2),
                reader.IsDBNull(3) ? null : reader.GetInt64(3)));
        }

        return tags;
    }

    /// <inheritdoc />
    public Task<Tag> CreateTagAsync(string name, CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => CreateTagCoreAsync(name, null, token), cancellationToken);

    /// <inheritdoc />
    public Task<Tag> CreateTagAsync(
        string name,
        long? groupId,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => CreateTagCoreAsync(name, groupId, token), cancellationToken);

    private async Task<Tag> CreateTagCoreAsync(
        string name,
        long? groupId,
        CancellationToken cancellationToken)
    {
        var normalizedName = NormalizeTagName(name);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        if (groupId is { } group)
        {
            await EnsureTagGroupExistsAsync(connection, group, cancellationToken).ConfigureAwait(false);
        }

        using (var existing = connection.CreateCommand())
        {
            existing.CommandText = "SELECT COUNT(*) FROM tags WHERE name = @name;";
            existing.Parameters.AddWithValue("@name", normalizedName);
            var count = Convert.ToInt32(
                await existing.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            if (count > 0)
            {
                throw new InvalidOperationException($"标签“{normalizedName}”已存在。");
            }
        }

        try
        {
            using var insert = connection.CreateCommand();
            insert.CommandText =
                "INSERT INTO tags (name, group_id) VALUES (@name, @groupId); SELECT last_insert_rowid();";
            insert.Parameters.AddWithValue("@name", normalizedName);
            insert.Parameters.AddWithValue("@groupId", (object?)groupId ?? DBNull.Value);
            var id = Convert.ToInt64(
                await insert.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            return new Tag(id, normalizedName, 0, groupId);
        }
        catch (SqliteException exception) when (exception.SqliteErrorCode == 19)
        {
            throw new InvalidOperationException($"标签“{normalizedName}”已存在。", exception);
        }
    }

    /// <inheritdoc />
    public Task RenameTagAsync(
        long tagId,
        string name,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RenameTagCoreAsync(tagId, name, token), cancellationToken);

    private async Task RenameTagCoreAsync(
        long tagId,
        string name,
        CancellationToken cancellationToken)
    {
        var normalizedName = NormalizeTagName(name);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        using (var existing = connection.CreateCommand())
        {
            existing.CommandText = "SELECT COUNT(*) FROM tags WHERE name = @name AND id <> @id;";
            existing.Parameters.AddWithValue("@name", normalizedName);
            existing.Parameters.AddWithValue("@id", tagId);
            var count = Convert.ToInt32(
                await existing.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            if (count > 0)
            {
                throw new InvalidOperationException($"标签“{normalizedName}”已存在。");
            }
        }

        try
        {
            using var update = connection.CreateCommand();
            update.CommandText = "UPDATE tags SET name = @name WHERE id = @id;";
            update.Parameters.AddWithValue("@name", normalizedName);
            update.Parameters.AddWithValue("@id", tagId);
            await update.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }
        catch (SqliteException exception) when (exception.SqliteErrorCode == 19)
        {
            throw new InvalidOperationException($"标签“{normalizedName}”已存在。", exception);
        }
    }

    /// <inheritdoc />
    public Task DeleteTagAsync(long tagId, CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => DeleteTagCoreAsync(tagId, token), cancellationToken);

    private async Task DeleteTagCoreAsync(long tagId, CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = "DELETE FROM tags WHERE id = @id;";
        command.Parameters.AddWithValue("@id", tagId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<TagGroup>> GetTagGroupsAsync(CancellationToken cancellationToken = default) =>
        _work.RunAsync(GetTagGroupsCoreAsync, cancellationToken);

    private async Task<IReadOnlyList<TagGroup>> GetTagGroupsCoreAsync(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = "SELECT id, name FROM tag_groups ORDER BY name;";

        var groups = new List<TagGroup>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            groups.Add(new TagGroup(reader.GetInt64(0), reader.GetString(1)));
        }

        return groups;
    }

    /// <inheritdoc />
    public Task<TagGroup> CreateTagGroupAsync(string name, CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => CreateTagGroupCoreAsync(name, token), cancellationToken);

    private async Task<TagGroup> CreateTagGroupCoreAsync(string name, CancellationToken cancellationToken)
    {
        var normalizedName = NormalizeTagGroupName(name);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        using (var existing = connection.CreateCommand())
        {
            existing.CommandText = "SELECT COUNT(*) FROM tag_groups WHERE name = @name;";
            existing.Parameters.AddWithValue("@name", normalizedName);
            var count = Convert.ToInt32(
                await existing.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            if (count > 0)
            {
                throw new InvalidOperationException($"分组“{normalizedName}”已存在。");
            }
        }

        try
        {
            using var insert = connection.CreateCommand();
            insert.CommandText = "INSERT INTO tag_groups (name) VALUES (@name); SELECT last_insert_rowid();";
            insert.Parameters.AddWithValue("@name", normalizedName);
            var id = Convert.ToInt64(
                await insert.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            return new TagGroup(id, normalizedName);
        }
        catch (SqliteException exception) when (exception.SqliteErrorCode == 19)
        {
            throw new InvalidOperationException($"分组“{normalizedName}”已存在。", exception);
        }
    }

    /// <inheritdoc />
    public Task RenameTagGroupAsync(
        long groupId,
        string name,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RenameTagGroupCoreAsync(groupId, name, token), cancellationToken);

    private async Task RenameTagGroupCoreAsync(
        long groupId,
        string name,
        CancellationToken cancellationToken)
    {
        var normalizedName = NormalizeTagGroupName(name);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        using (var existing = connection.CreateCommand())
        {
            existing.CommandText = "SELECT COUNT(*) FROM tag_groups WHERE name = @name AND id <> @id;";
            existing.Parameters.AddWithValue("@name", normalizedName);
            existing.Parameters.AddWithValue("@id", groupId);
            var count = Convert.ToInt32(
                await existing.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
                CultureInfo.InvariantCulture);

            if (count > 0)
            {
                throw new InvalidOperationException($"分组“{normalizedName}”已存在。");
            }
        }

        try
        {
            using var update = connection.CreateCommand();
            update.CommandText = "UPDATE tag_groups SET name = @name WHERE id = @id;";
            update.Parameters.AddWithValue("@name", normalizedName);
            update.Parameters.AddWithValue("@id", groupId);
            await update.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }
        catch (SqliteException exception) when (exception.SqliteErrorCode == 19)
        {
            throw new InvalidOperationException($"分组“{normalizedName}”已存在。", exception);
        }
    }

    /// <inheritdoc />
    public Task DeleteTagGroupAsync(long groupId, CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => DeleteTagGroupCoreAsync(groupId, token), cancellationToken);

    private async Task DeleteTagGroupCoreAsync(long groupId, CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        // The tags of the group are kept and become ungrouped. The foreign key would do the same,
        // but the update is explicit so the result does not depend on foreign key enforcement.
        using (var detach = connection.CreateCommand())
        {
            detach.Transaction = transaction;
            detach.CommandText = "UPDATE tags SET group_id = NULL WHERE group_id = @id;";
            detach.Parameters.AddWithValue("@id", groupId);
            await detach.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        using (var delete = connection.CreateCommand())
        {
            delete.Transaction = transaction;
            delete.CommandText = "DELETE FROM tag_groups WHERE id = @id;";
            delete.Parameters.AddWithValue("@id", groupId);
            await delete.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        transaction.Commit();
    }

    /// <inheritdoc />
    public Task SetTagGroupAsync(
        long tagId,
        long? groupId,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => SetTagGroupCoreAsync(tagId, groupId, token), cancellationToken);

    private async Task SetTagGroupCoreAsync(
        long tagId,
        long? groupId,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);

        if (groupId is { } group)
        {
            await EnsureTagGroupExistsAsync(connection, group, cancellationToken).ConfigureAwait(false);
        }

        using var command = connection.CreateCommand();
        command.CommandText = "UPDATE tags SET group_id = @groupId WHERE id = @tagId;";
        command.Parameters.AddWithValue("@groupId", (object?)groupId ?? DBNull.Value);
        command.Parameters.AddWithValue("@tagId", tagId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <summary>Throws when the group no longer exists, so a tag is never attached to a missing group.</summary>
    private static async Task EnsureTagGroupExistsAsync(
        SqliteConnection connection,
        long groupId,
        CancellationToken cancellationToken)
    {
        using var command = connection.CreateCommand();
        command.CommandText = "SELECT COUNT(*) FROM tag_groups WHERE id = @id;";
        command.Parameters.AddWithValue("@id", groupId);

        var count = Convert.ToInt32(
            await command.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
            CultureInfo.InvariantCulture);

        if (count == 0)
        {
            throw new InvalidOperationException("分组不存在。");
        }
    }

    /// <inheritdoc />
    public Task<IReadOnlyDictionary<long, IReadOnlyList<Tag>>> GetAllMediaTagsAsync(
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(GetAllMediaTagsCoreAsync, cancellationToken);

    private async Task<IReadOnlyDictionary<long, IReadOnlyList<Tag>>> GetAllMediaTagsCoreAsync(
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            SELECT mt.media_id, t.id, t.name,
                   (SELECT COUNT(*) FROM media_tags AS c WHERE c.tag_id = t.id),
                   t.group_id
            FROM media_tags AS mt
            JOIN tags AS t ON t.id = mt.tag_id
            ORDER BY t.name, t.id;
            """;

        var result = new Dictionary<long, IReadOnlyList<Tag>>();
        var buffers = new Dictionary<long, List<Tag>>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            var mediaId = reader.GetInt64(0);

            if (!buffers.TryGetValue(mediaId, out var tags))
            {
                tags = [];
                buffers.Add(mediaId, tags);
                result.Add(mediaId, tags);
            }

            tags.Add(new Tag(
                reader.GetInt64(1),
                reader.GetString(2),
                reader.GetInt32(3),
                reader.IsDBNull(4) ? null : reader.GetInt64(4)));
        }

        return result;
    }

    /// <inheritdoc />
    public Task AddTagToMediaAsync(
        IReadOnlyList<long> mediaIds,
        long tagId,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => AddTagToMediaCoreAsync(mediaIds, tagId, token), cancellationToken);

    private async Task AddTagToMediaCoreAsync(
        IReadOnlyList<long> mediaIds,
        long tagId,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(mediaIds);
        ObjectDisposedException.ThrowIf(_disposed, this);

        if (mediaIds.Count == 0)
        {
            return;
        }

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        foreach (var chunk in Chunk(mediaIds))
        {
            using var command = connection.CreateCommand();
            command.Transaction = transaction;

            var names = new string[chunk.Count];

            for (var i = 0; i < chunk.Count; i++)
            {
                names[i] = "@id" + i.ToString(CultureInfo.InvariantCulture);
                command.Parameters.AddWithValue(names[i], chunk[i]);
            }

            command.Parameters.AddWithValue("@tagId", tagId);
            command.CommandText =
                $"INSERT OR IGNORE INTO media_tags (media_id, tag_id) " +
                $"SELECT id, @tagId FROM media WHERE id IN ({string.Join(", ", names)});";
            await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        transaction.Commit();
    }

    /// <inheritdoc />
    public Task RemoveTagFromMediaAsync(
        IReadOnlyList<long> mediaIds,
        long tagId,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RemoveTagFromMediaCoreAsync(mediaIds, tagId, token), cancellationToken);

    private async Task RemoveTagFromMediaCoreAsync(
        IReadOnlyList<long> mediaIds,
        long tagId,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(mediaIds);
        ObjectDisposedException.ThrowIf(_disposed, this);

        if (mediaIds.Count == 0)
        {
            return;
        }

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var transaction = connection.BeginTransaction();

        foreach (var chunk in Chunk(mediaIds))
        {
            using var command = connection.CreateCommand();
            command.Transaction = transaction;

            var names = new string[chunk.Count];

            for (var i = 0; i < chunk.Count; i++)
            {
                names[i] = "@id" + i.ToString(CultureInfo.InvariantCulture);
                command.Parameters.AddWithValue(names[i], chunk[i]);
            }

            command.Parameters.AddWithValue("@tagId", tagId);
            command.CommandText =
                $"DELETE FROM media_tags WHERE tag_id = @tagId AND media_id IN ({string.Join(", ", names)});";
            await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
        }

        transaction.Commit();
    }

    /// <inheritdoc />
    public Task<MediaMetadata?> GetMetadataAsync(
        long mediaId,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => GetMetadataCoreAsync(mediaId, token), cancellationToken);

    private async Task<MediaMetadata?> GetMetadataCoreAsync(
        long mediaId,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            SELECT width, height, duration_ms, video_codec, audio_codec, bitrate, frame_rate, extracted_at
            FROM media_metadata
            WHERE media_id = @mediaId;
            """;
        command.Parameters.AddWithValue("@mediaId", mediaId);

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        if (!await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            return null;
        }

        return new MediaMetadata
        {
            Width = reader.IsDBNull(0) ? null : reader.GetInt32(0),
            Height = reader.IsDBNull(1) ? null : reader.GetInt32(1),
            Duration = reader.IsDBNull(2) ? null : TimeSpan.FromMilliseconds(reader.GetInt64(2)),
            VideoCodec = reader.IsDBNull(3) ? null : reader.GetString(3),
            AudioCodec = reader.IsDBNull(4) ? null : reader.GetString(4),
            Bitrate = reader.IsDBNull(5) ? null : reader.GetInt64(5),
            FrameRate = reader.IsDBNull(6) ? null : reader.GetDouble(6),
            ExtractedAt = ParseTimestamp(reader.GetString(7))
        };
    }

    /// <inheritdoc />
    public Task SaveMetadataAsync(
        long mediaId,
        MediaMetadata metadata,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => SaveMetadataCoreAsync(mediaId, metadata, token), cancellationToken);

    private async Task SaveMetadataCoreAsync(
        long mediaId,
        MediaMetadata metadata,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(metadata);
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            INSERT INTO media_metadata
                (media_id, width, height, duration_ms, video_codec, audio_codec, bitrate, frame_rate, extracted_at)
            VALUES
                (@mediaId, @width, @height, @durationMs, @videoCodec, @audioCodec, @bitrate, @frameRate, @extractedAt)
            ON CONFLICT(media_id) DO UPDATE SET
                width = excluded.width,
                height = excluded.height,
                duration_ms = excluded.duration_ms,
                video_codec = excluded.video_codec,
                audio_codec = excluded.audio_codec,
                bitrate = excluded.bitrate,
                frame_rate = excluded.frame_rate,
                extracted_at = excluded.extracted_at;
            """;

        var extractedAt = metadata.ExtractedAt == default ? DateTimeOffset.UtcNow : metadata.ExtractedAt;

        command.Parameters.AddWithValue("@mediaId", mediaId);
        command.Parameters.AddWithValue("@width", (object?)metadata.Width ?? DBNull.Value);
        command.Parameters.AddWithValue("@height", (object?)metadata.Height ?? DBNull.Value);
        command.Parameters.AddWithValue(
            "@durationMs",
            metadata.Duration is { } duration ? (long)duration.TotalMilliseconds : DBNull.Value);
        command.Parameters.AddWithValue("@videoCodec", (object?)metadata.VideoCodec ?? DBNull.Value);
        command.Parameters.AddWithValue("@audioCodec", (object?)metadata.AudioCodec ?? DBNull.Value);
        command.Parameters.AddWithValue("@bitrate", (object?)metadata.Bitrate ?? DBNull.Value);
        command.Parameters.AddWithValue("@frameRate", (object?)metadata.FrameRate ?? DBNull.Value);
        command.Parameters.AddWithValue("@extractedAt", FormatTimestamp(extractedAt));

        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task<IReadOnlyList<MediaMarker>> GetMarkersAsync(
        long mediaId,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => GetMarkersCoreAsync(mediaId, token), cancellationToken);

    private async Task<IReadOnlyList<MediaMarker>> GetMarkersCoreAsync(
        long mediaId,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            SELECT id, media_id, position_ms, note, created_at
            FROM media_markers
            WHERE media_id = @mediaId
            ORDER BY position_ms, id;
            """;
        command.Parameters.AddWithValue("@mediaId", mediaId);

        var markers = new List<MediaMarker>();

        await using var reader = await command.ExecuteReaderAsync(cancellationToken).ConfigureAwait(false);

        while (await reader.ReadAsync(cancellationToken).ConfigureAwait(false))
        {
            markers.Add(new MediaMarker
            {
                Id = reader.GetInt64(0),
                MediaId = reader.GetInt64(1),
                PositionMs = reader.GetInt64(2),
                Note = reader.GetString(3),
                CreatedAt = ParseTimestamp(reader.GetString(4))
            });
        }

        return markers;
    }

    /// <inheritdoc />
    public Task<MediaMarker> AddMarkerAsync(
        long mediaId,
        long positionMs,
        string? note,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => AddMarkerCoreAsync(mediaId, positionMs, note, token), cancellationToken);

    private async Task<MediaMarker> AddMarkerCoreAsync(
        long mediaId,
        long positionMs,
        string? note,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        if (positionMs < 0)
        {
            throw new ArgumentOutOfRangeException(nameof(positionMs), positionMs, "标记位置不能为负数。");
        }

        var normalizedNote = MediaMarker.NormalizeNote(note);
        var createdAt = DateTimeOffset.UtcNow;

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = """
            INSERT INTO media_markers (media_id, position_ms, note, created_at)
            VALUES (@mediaId, @positionMs, @note, @createdAt)
            RETURNING id;
            """;
        command.Parameters.AddWithValue("@mediaId", mediaId);
        command.Parameters.AddWithValue("@positionMs", positionMs);
        command.Parameters.AddWithValue("@note", normalizedNote);
        command.Parameters.AddWithValue("@createdAt", FormatTimestamp(createdAt));

        var id = Convert.ToInt64(
            await command.ExecuteScalarAsync(cancellationToken).ConfigureAwait(false),
            CultureInfo.InvariantCulture);

        return new MediaMarker
        {
            Id = id,
            MediaId = mediaId,
            PositionMs = positionMs,
            Note = normalizedNote,
            CreatedAt = createdAt
        };
    }

    /// <inheritdoc />
    public Task UpdateMarkerNoteAsync(
        long markerId,
        string? note,
        CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => UpdateMarkerNoteCoreAsync(markerId, note, token), cancellationToken);

    private async Task UpdateMarkerNoteCoreAsync(
        long markerId,
        string? note,
        CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = "UPDATE media_markers SET note = @note WHERE id = @id;";
        command.Parameters.AddWithValue("@note", MediaMarker.NormalizeNote(note));
        command.Parameters.AddWithValue("@id", markerId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public Task RemoveMarkerAsync(long markerId, CancellationToken cancellationToken = default) =>
        _work.RunAsync(token => RemoveMarkerCoreAsync(markerId, token), cancellationToken);

    private async Task RemoveMarkerCoreAsync(long markerId, CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        await using var connection = await OpenConnectionAsync(cancellationToken).ConfigureAwait(false);
        using var command = connection.CreateCommand();
        command.CommandText = "DELETE FROM media_markers WHERE id = @id;";
        command.Parameters.AddWithValue("@id", markerId);
        await command.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);
    }

    /// <inheritdoc />
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _initializeLock.Dispose();
    }

    private async Task<SqliteConnection> OpenConnectionAsync(CancellationToken cancellationToken)
    {
        var builder = new SqliteConnectionStringBuilder
        {
            DataSource = Library.DatabasePath,
            Mode = SqliteOpenMode.ReadWriteCreate,
            Pooling = false,
            DefaultTimeout = 5
        };

        var connection = new SqliteConnection(builder.ToString());

        try
        {
            await connection.OpenAsync(cancellationToken).ConfigureAwait(false);

            using var pragma = connection.CreateCommand();
            pragma.CommandText = "PRAGMA foreign_keys = ON;";
            await pragma.ExecuteNonQueryAsync(cancellationToken).ConfigureAwait(false);

            return connection;
        }
        catch
        {
            await connection.DisposeAsync().ConfigureAwait(false);
            throw;
        }
    }

    private static string BuildFilter(MediaQuery query, SqliteCommand command)
    {
        var clauses = new List<string>();

        if (query.LocationKind is { } locationKind)
        {
            clauses.Add("location_kind = @locationKind");
            command.Parameters.AddWithValue("@locationKind", (int)locationKind);

            if (query.Folder is not null)
            {
                command.Parameters.AddWithValue("@folder", query.Folder);

                if (query.IncludeSubfolders)
                {
                    // An empty folder means the library root: every stored folder is a descendant.
                    var prefix = query.Folder.Length == 0
                        ? "%"
                        : EscapeLike(query.Folder + "\\") + "%";
                    clauses.Add("(folder = @folder OR folder LIKE @folderPrefix ESCAPE '\\')");
                    command.Parameters.AddWithValue("@folderPrefix", prefix);
                }
                else
                {
                    clauses.Add("folder = @folder");
                }
            }
        }

        if (query.UnratedOnly)
        {
            clauses.Add("rating = 0");
        }

        if (query.MinRating is { } minRating)
        {
            clauses.Add("rating >= @minRating");
            command.Parameters.AddWithValue("@minRating", minRating);
        }

        var tagIds = query.TagIds.Distinct().ToList();

        if (tagIds.Count > 0)
        {
            var chunks = Chunk(tagIds);
            var groups = new List<string>(chunks.Count);
            var parameterIndex = 0;

            foreach (var chunk in chunks)
            {
                var names = new string[chunk.Count];

                for (var i = 0; i < chunk.Count; i++)
                {
                    var name = "@tag" + parameterIndex.ToString(CultureInfo.InvariantCulture);
                    names[i] = name;
                    command.Parameters.AddWithValue(name, chunk[i]);
                    parameterIndex++;
                }

                groups.Add("(" + string.Join(", ", names) + ")");
            }

            var tagFilter = string.Join(" OR tag_id IN ", groups);

            if (query.TagMatch == TagMatchMode.All)
            {
                clauses.Add(
                    "id IN (SELECT media_id FROM media_tags " +
                    $"WHERE tag_id IN {tagFilter} GROUP BY media_id " +
                    $"HAVING COUNT(DISTINCT tag_id) = @tagCount)");
                command.Parameters.AddWithValue("@tagCount", tagIds.Count);
            }
            else
            {
                clauses.Add(
                    $"id IN (SELECT media_id FROM media_tags WHERE tag_id IN {tagFilter})");
            }
        }

        if (!string.IsNullOrEmpty(query.SearchText))
        {
            clauses.Add("file_name LIKE @search ESCAPE '\\'");
            command.Parameters.AddWithValue("@search", "%" + EscapeLike(query.SearchText) + "%");
        }

        return clauses.Count == 0 ? string.Empty : "WHERE " + string.Join(" AND ", clauses);
    }

    private static MediaRecord ReadMediaRecord(SqliteDataReader reader) => new()
    {
        Id = reader.GetInt64(0),
        LocationKind = (MediaLocationKind)reader.GetInt32(1),
        StoredPath = reader.GetString(2),
        Folder = reader.GetString(3),
        FileName = reader.GetString(4),
        Kind = (MediaKind)reader.GetInt32(5),
        SizeBytes = reader.GetInt64(6),
        LastWriteTime = ParseTimestamp(reader.GetString(7)),
        ImportedAt = ParseTimestamp(reader.GetString(8)),
        Rating = reader.GetInt32(9)
    };

    private static string EscapeLike(string value) =>
        value.Replace("\\", "\\\\", StringComparison.Ordinal)
            .Replace("%", "\\%", StringComparison.Ordinal)
            .Replace("_", "\\_", StringComparison.Ordinal);

    private static string NormalizeTagName(string name)
    {
        var normalized = (name ?? string.Empty).Trim();

        if (normalized.Length == 0)
        {
            throw new ArgumentException("标签名称不能为空。", nameof(name));
        }

        if (normalized.Length > 50)
        {
            throw new ArgumentException("标签名称不能超过 50 个字符。", nameof(name));
        }

        return normalized;
    }

    private static string NormalizeTagGroupName(string name)
    {
        var normalized = (name ?? string.Empty).Trim();

        if (normalized.Length == 0)
        {
            throw new ArgumentException("分组名称不能为空。", nameof(name));
        }

        if (normalized.Length > 50)
        {
            throw new ArgumentException("分组名称不能超过 50 个字符。", nameof(name));
        }

        return normalized;
    }

    private static string FormatTimestamp(DateTimeOffset value) =>
        value.ToUniversalTime().ToString("O", CultureInfo.InvariantCulture);

    private static DateTimeOffset ParseTimestamp(string value) =>
        DateTimeOffset.Parse(value, CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind);

    private static List<List<long>> Chunk(IReadOnlyList<long> ids)
    {
        var chunks = new List<List<long>>();

        for (var index = 0; index < ids.Count; index += MaxParametersPerStatement)
        {
            var count = Math.Min(MaxParametersPerStatement, ids.Count - index);
            var chunk = new List<long>(count);

            for (var offset = 0; offset < count; offset++)
            {
                chunk.Add(ids[index + offset]);
            }

            chunks.Add(chunk);
        }

        return chunks;
    }
}
