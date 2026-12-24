# FrameShelf 数据格式兼容性契约

> 适用范围：资源库内 `.frameshelf/` 全部文件（`library.json`、`library.db`、`thumbnails/`）与应用级配置 `%LOCALAPPDATA%\FrameShelf\settings.json`。
>
> 编写依据：归档的 WPF 实现（位于 `archive/wpf` 分支，`src/FrameShelf.App`；旧文档中的 `legacy/wpf/` 路径对应其归档位置）源码逐行核对，并对照旧版架构文档。**文档与源码不一致时以源码为准**，差异列在 §8「待确认与文档差异」。
>
> 约定：文中 `App/` 与 `legacy/wpf/` 路径均指存档分支中的旧版 WPF 实现；当前 Rust 实现遵循同一数据格式契约，当前架构见 `docs/ARCHITECTURE.md`。`library_info` 中未知键、JSON 未知字段的兼容原则见 §8。

---

## 1. 资源库目录布局

### 1.1 目录与文件

```text
<资源库根目录>/
├─ .frameshelf/                       # 资源库数据目录（隐藏属性，尽力而为）
│  ├─ library.json                    # 库标识：formatVersion / name / createdAt
│  ├─ library.db                      # SQLite 数据库（WAL 模式）
│  ├─ library.db-wal                  # WAL 日志（运行时由 SQLite 生成）
│  ├─ library.db-shm                  # WAL 共享内存（运行时由 SQLite 生成）
│  ├─ pending-folder-rename.json      # 文件夹重命名的事前日志（仅在重命名进行中存在，见下）
│  └─ thumbnails/                     # 缩略图缓存
│     ├─ <media.id>.jpg               # 每条媒体一个缓存文件
│     └─ <media.id>.<guid:N>.tmp      # 生成中的临时文件（完成后原子改名/清理）
└─ ...                                # 复制/剪切导入的媒体（按文件夹组织）
```

`pending-folder-rename.json` 是 Rust 实现新增的事前日志：重命名文件夹前先落盘，磁盘改名与
记录改写之间崩溃（或记录改写失败且无法恢复原名）时，下次打开资源库会据此把记录补齐，
随后删除该文件。它不属于旧版契约，旧版会忽略这个未知文件。

依据：

- 目录/文件名常量：`App/Models/Library.cs:10-13`（`.frameshelf` / `library.json` / `library.db` / `thumbnails`）；路径组合 `App/Models/Library.cs:32-38`。
- 资源库根路径规范化：`Path.GetFullPath(rootPath)` 并去掉末尾目录分隔符（`App/Models/Library.cs:18-24`）。
- 创建时建立 `.frameshelf` 目录并尽力设置 `FileAttributes.Hidden`（失败不阻断）；`App/Services/LibraryService.cs:70-74`、`167-177`。
- 文件夹树遍历与导入扫描跳过 `.frameshelf`（不区分大小写）：`App/Services/LibraryOrganizer.cs:81-86`、`App/Models/Library.cs:76-78`。
- 资源库判定：文件夹下存在 `.frameshelf/library.json` 即视为资源库；`App/Services/LibraryService.cs:19-39`。
- 数据库连接：数据源 `.frameshelf/library.db`，`Mode=ReadWriteCreate`、`Pooling=false`、`DefaultTimeout=5`；`App/Services/SqliteLibraryStore.cs:1625-1633`。
- WAL：初始化时执行 `PRAGMA journal_mode = WAL;`（`App/Services/SqliteLibraryStore.cs:146-150`）；每连接打开后执行 `PRAGMA foreign_keys = ON;`（`App/Services/SqliteLibraryStore.cs:1641-1643`）。`docs/ARCHITECTURE.md:57-62` 的目录示意与此一致。

### 1.2 缩略图缓存

> 注：下表描述旧版 WPF 基线（`legacy/wpf`）的契约；Rust 实现已将视频缩略图兜底从外部 ffmpeg 改为复用随包 `libmpv-2.dll` 截帧，并在读取旧版 `settings.json` 时忽略 `ffmpegPath`、保存时不再写出该字段。

| 项目 | 契约 | 源码依据 |
| --- | --- | --- |
| 目录 | `<资源库根>/.frameshelf/thumbnails/` | `App/Models/Library.cs:13,38` |
| 文件名 | `<media.id>.jpg`（id 用 `CultureInfo.InvariantCulture` 转字符串） | `App/Services/ThumbnailService.cs:361-364`；删除时同一规则 `App/Services/LibraryOrganizer.cs:762-769` |
| 临时文件 | `<id>.<Guid:N>.tmp`，与最终文件同目录；生成成功后 `File.Move(temp, thumb, overwrite: true)` 原子替换，`finally` 中尽量删除临时文件 | `App/Services/ThumbnailService.cs:202-204`、`216-228`、`242-245` |
| 文件格式 | JPEG。SkiaSharp 编码为 JPEG、质量 85（`SkiaImageThumbnailGenerator`）；Shell 生成器重编码为 JPEG、质量 85（`JpegBitmapEncoder`）；ffmpeg 写 `.tmp` 时使用 `-f image2 -update 1`（单帧，预期为 JPEG/MJPEG 字节流） | `App/Services/SkiaImageThumbnailGenerator.cs:13,78`；`App/Services/ShellThumbnailGenerator.cs:19,161-171`；`App/Services/FfmpegThumbnailGenerator.cs:79-84`（ffmpeg 输出编码待用旧版夹具验证文件头，见 §8 第 2 条） |
| 尺寸 | 限制在 480×480 以内，不放大；ffmpeg 缩放滤镜 `scale='min(480,iw)':'min(480,ih)':force_original_aspect_ratio=decrease`；Skia 保持比例缩放到 480 框内、白底不透明 | `App/Services/ThumbnailService.cs:19-20`、`App/Services/SkiaImageThumbnailGenerator.cs:12,108-117,149-165`、`App/Services/FfmpegThumbnailGenerator.cs:15-16`、`App/Services/ShellThumbnailGenerator.cs:18,249-264` |
| 生成优先级 | Windows Shell（`SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY`，失败再用 `SIIGBF_BIGGERSIZEOK` 且排除正方形图标）→ 视频用 ffmpeg（先 `-ss 1` 再 `-ss 0`）/ 图片用 SkiaSharp → 占位图 | `App/Services/ThumbnailService.cs:248-270`、`App/Services/ShellThumbnailGenerator.cs:132-147,242-243`、`App/Services/FfmpegThumbnailGenerator.cs:32-38` |
| 命中条件 | 媒体文件必须存在（不存在返回 `null`，不生成）；缩略图存在且 `mediaWrite - thumbnailWrite <= 1 秒` 即视为新鲜（吸收文件系统时间戳精度） | `App/Services/ThumbnailService.cs:26,94-100,328-359` |
| 访问时间 | 提示 LRU 顺序的“最近访问时间”就是缩略图文件自身的 LastAccessTimeUtc；命中时后台调用 `Touch`，距上次超过 1 分钟才写回一次 | `App/Services/ThumbnailCache.cs:22-23,31-53`、`App/Services/ThumbnailService.cs:102-108` |
| 容量上限 | 来自 `settings.json` 的 `thumbnailCacheLimitBytes`（每资源库独立计算）：默认 `1073741824`（1 GiB）；`0` 表示不限；负数在读取设置时回退默认值。`limit <= 0` 时不清理 | `App/Models/AppSettings.cs:11,87`、`App/Services/AppSettingsService.cs:194-197`、`App/Services/ThumbnailService.cs:273-290`、`App/Services/ThumbnailCache.cs:80,88,119-122` |
| 清理触发 | ① 打开资源库时后台调用（`MainViewModel`）；② 生成新缩略图后；③ 缓存命中时后台检查 | `App/ViewModels/MainViewModel.cs:1378-1379`、`App/Services/ThumbnailService.cs:107,230` |
| 清理规则 | 只统计 `thumbnails/` 顶层扩展名为 `.jpg` 的文件（不区分大小写，不递归）；当前总大小 > 上限时，按 `LastAccessUtc` 升序（相同时按路径 Ordinal 升序）逐个删除，直到总大小 ≤ 上限 × 0.9（`TrimTargetRatio`）；删除中被占用等 IO 错误则保留、下次再试 | `App/Services/ThumbnailCache.cs:16-20,112-173,183-205` |
| 元数据删除 | 删除文件夹时，对 `RemoveMediaInFolderAsync` 返回的 id 删除 `<id>.jpg`（失败忽略）；单条/批量移出媒体不主动删除缩略图缓存，残留文件由 LRU 清理 | `App/Services/LibraryOrganizer.cs:664-665,762-779`、`App/ViewModels/MainViewModel.cs:985` |

---

## 2. `library.json`

- 位置：`<资源库根>/.frameshelf/library.json`（`App/Models/Library.cs:11,34`）。
- 序列化：`System.Text.Json`，`PropertyNamingPolicy = CamelCase`，`WriteIndented = true`（`App/Services/LibraryService.cs:12-16`）。
- 反序列化失败 / 内容为 `null` → 抛出“资源库标识文件已损坏。”，拒绝打开（`App/Services/LibraryService.cs:109-122`）。

| JSON 字段 | C# 属性 | 类型 | 默认值 | 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `formatVersion` | `FormatVersion` | 整数 | `1` | 资源库格式版本。当前只接受 `1`：大于当前版本提示“由更新版本创建，无法打开”，小于当前版本提示“格式版本不受支持” | `App/Models/LibraryManifest.cs:8`、`App/Models/Library.cs:16`、`App/Services/LibraryService.cs:124-132` |
| `name` | `Name` | 字符串 | `""` | 资源库显示名称。创建时去首尾空白，空则回退为根文件夹名（再空则用完整路径）；打开时若为空白回退为根文件夹名 | `App/Models/LibraryManifest.cs:10`、`App/Services/LibraryService.cs:58-68,134-136` |
| `createdAt` | `CreatedAt` | `DateTimeOffset`（ISO 8601 字符串） | `default`（创建时写入 `DateTimeOffset.UtcNow`） | 创建时间（UTC） | `App/Models/LibraryManifest.cs:12`、`App/Services/LibraryService.cs:80` |

典型内容（缩进与 camelCase 与旧版一致；时间值取决于创建时刻）：

```json
{
  "formatVersion": 1,
  "name": "示例资源库",
  "createdAt": "2026-12-19T08:30:00+00:00"
}
```

创建顺序（`App/Services/LibraryService.cs:42-90`）：若已是资源库抛“该文件夹已经是资源库。”→ 建根目录与 `.frameshelf` → 写 `library.json` → 打开并初始化 `library.db`（建表、写 `schema_version`）。

---

## 3. `library.db` SQLite schema

### 3.1 表清单总览

共 **8 张显式业务表**：`library_info`、`media`、`media_metadata`、`tag_groups`、`tags`、`media_tags`、`media_markers`、`folder_order`；另有 5 个显式索引与 SQLite 为 `AUTOINCREMENT` 自动维护的 `sqlite_sequence` 内部表。完整建表语句见 `App/Services/SqliteLibraryStore.cs:29-88`，与 `docs/ARCHITECTURE.md:385-455` 一致。

### 3.2 逐表定义

#### 3.2.1 `library_info`（键值信息）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `key` | TEXT | 是（PRIMARY KEY 隐含） | 无 | 主键 | `App/Services/SqliteLibraryStore.cs:30-31` |
| `value` | TEXT | 是 | 无 | 键值内容（字符串） | `App/Services/SqliteLibraryStore.cs:32` |

实际使用的键：

- `schema_version`：值为整数字符串 `"1"`；新建库若不存在该行则插入当前版本 `1`（`App/Services/SqliteLibraryStore.cs:160-178`）。读取时用整数解析，解析失败抛“该资源库的格式版本不受支持。”；`> 1` 抛“该资源库由更新版本的 FrameShelf 创建，无法打开。”；`< 1` 抛“该资源库的格式版本不受支持。”（同文件 `180-193`）。
- `folder_sort_mode`：顶层文件夹排序方式，值为 `"manual"` 或 `"name"`（常量定义 `App/Services/SqliteLibraryStore.cs:17-20`）。读取时仅当值为 `manual`（不区分大小写）时视为手动排序，其它值或缺少该行均视为 `name`（同文件 `767-790`）；保存时以 `INSERT … ON CONFLICT(key) DO UPDATE` 写入（同文件 `843-855`），且总是与 `folder_order` 重写处于同一事务。
- 源码中没有任何其它键的读写；未知键请原样保留、不要删除（扩展兼容原则见 §8）。

#### 3.2.2 `media`（媒体条目）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `id` | INTEGER | 是 | 自增 | `PRIMARY KEY AUTOINCREMENT`；稳定标识，缩略图文件名与外键都基于它 | `App/Services/SqliteLibraryStore.cs:35`；`docs/ARCHITECTURE.md:395,459` |
| `location_kind` | INTEGER | 是 | 无 | `CHECK (location_kind IN (0, 1))`；`0` = 库内文件（`Library`），`1` = 外部引用（`Referenced`） | `App/Services/SqliteLibraryStore.cs:36`；枚举 `App/Models/MediaLocationKind.cs:6-12` |
| `path` | TEXT | 是 | 无 | `COLLATE NOCASE`；库内为相对资源库根目录的路径，外部引用为绝对路径（§5） | `App/Services/SqliteLibraryStore.cs:37`；`App/Models/MediaRecord.cs:14-18` |
| `folder` | TEXT | 是 | 无 | `COLLATE NOCASE`；`path` 的目录部分；库内根目录为空字符串 `""`，外部引用为绝对目录 | `App/Services/SqliteLibraryStore.cs:38`；`App/Models/MediaRecord.cs:20-21`；`App/Services/ImportService.cs:113` |
| `file_name` | TEXT | 是 | 无 | 文件名（含扩展名） | `App/Services/SqliteLibraryStore.cs:39`；`App/Models/MediaRecord.cs:23` |
| `kind` | INTEGER | 是 | 无 | `CHECK (kind IN (0, 1))`；`0` = 图片，`1` = 视频 | `App/Services/SqliteLibraryStore.cs:40`；`App/Models/MediaKind.cs:3-7` |
| `size_bytes` | INTEGER | 是 | 无 | 文件大小（字节） | `App/Services/SqliteLibraryStore.cs:41` |
| `modified_at` | TEXT | 是 | 无 | 文件最后修改时间，UTC ISO 8601 `"O"` 格式（§3.4） | `App/Services/SqliteLibraryStore.cs:42,1796-1797` |
| `imported_at` | TEXT | 是 | 无 | 导入时间，UTC ISO 8601 `"O"` 格式；插入时若 `record.ImportedAt == default` 则取 `DateTimeOffset.UtcNow` | `App/Services/SqliteLibraryStore.cs:43,490,499` |
| `rating` | INTEGER | 是 | `0` | `CHECK (rating BETWEEN 0 AND 5)`；0 = 未评分 | `App/Services/SqliteLibraryStore.cs:44,874-877` |
| — | — | — | — | 表级唯一约束 `UNIQUE (location_kind, path)`（因 `path` 为 `COLLATE NOCASE`，比较不区分大小写） | `App/Services/SqliteLibraryStore.cs:45` |

写入语义：

- 插入 SQL 显式列出全部列，`ON CONFLICT(location_kind, path) DO NOTHING`（重复路径静默跳过）；`App/Services/SqliteLibraryStore.cs:466-470`。
- 删除单条/批量媒体：`DELETE FROM media WHERE id IN (…)`（外键开启时级联删除 `media_metadata`、`media_tags`、`media_markers`）；`App/Services/SqliteLibraryStore.cs:566`。
- 删除文件夹内媒体：`DELETE FROM media WHERE location_kind = 0 AND (folder = @folder OR folder LIKE @folderPrefix ESCAPE '\') RETURNING id`，前缀为 `folder + "\\" + "%"`；`App/Services/SqliteLibraryStore.cs:588-606`。
- 更新文件状态（大小/修改时间）：`App/Services/SqliteLibraryStore.cs:629-634`；移动：`UPDATE media SET path = @path, folder = @folder WHERE id = @id`（`655`）；重命名单个文件：`UPDATE media SET path = @path, file_name = @fileName WHERE id = @id`（`681`）；重命名文件夹：只对 `location_kind = 0` 且 `folder = @oldFolder OR folder LIKE @oldFolderPrefix` 的行，把 `path` 与 `folder` 的 `@oldFolder` 前缀替换为 `@newFolder`（`709-720`）。

#### 3.2.3 `media_metadata`（技术元数据）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `media_id` | INTEGER | 是（PRIMARY KEY 隐含） | 无 | `PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE` | `App/Services/SqliteLibraryStore.cs:48` |
| `width` | INTEGER | 否 | NULL | 宽度（像素） | `App/Services/SqliteLibraryStore.cs:49` |
| `height` | INTEGER | 否 | NULL | 高度（像素） | `App/Services/SqliteLibraryStore.cs:50` |
| `duration_ms` | INTEGER | 否 | NULL | 时长（毫秒），写入时 `(long)duration.TotalMilliseconds` | `App/Services/SqliteLibraryStore.cs:51,1473-1475` |
| `video_codec` | TEXT | 否 | NULL | 视频编码名 | `App/Services/SqliteLibraryStore.cs:52` |
| `audio_codec` | TEXT | 否 | NULL | 音频编码名 | `App/Services/SqliteLibraryStore.cs:53` |
| `bitrate` | INTEGER | 否 | NULL | 整体码率（bit/s） | `App/Services/SqliteLibraryStore.cs:54`；`App/Models/MediaMetadata.cs:18-19` |
| `frame_rate` | REAL | 否 | NULL | 帧率（帧/秒） | `App/Services/SqliteLibraryStore.cs:55` |
| `extracted_at` | TEXT | 是 | 无 | 提取时间，UTC ISO 8601 `"O"` 格式；默认 `DateTimeOffset.UtcNow` | `App/Services/SqliteLibraryStore.cs:56,1468,1480`；`App/Models/MediaMetadata.cs:24` |

写入语义：

- 写入为 upsert：`INSERT INTO media_metadata (…) VALUES (…) ON CONFLICT(media_id) DO UPDATE SET …`（全部列覆盖）；`App/Services/SqliteLibraryStore.cs:1452-1466`。`null` 对应 SQL `NULL`（`1470-1479`）。
- “已分析过”语义：文件缺失 → 不写行；文件存在但读不到任何可用信息 → 写入一行除 `extracted_at` 外全为 `NULL` 的空行；`App/Services/VideoDurationReader.cs:9-23,50-77`。后台时长索引只查询 `media.kind = 1 AND media_metadata.media_id IS NULL` 的视频（`App/Services/SqliteLibraryStore.cs:332-336`）；按时长排序时图片一律按 0 计，缺失时长或 `NULL` 也按 0 计（同文件 `95-98`）。

#### 3.2.4 `tag_groups`（标签分组）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `id` | INTEGER | 是 | 自增 | `PRIMARY KEY AUTOINCREMENT` | `App/Services/SqliteLibraryStore.cs:59` |
| `name` | TEXT | 是 | 无 | `UNIQUE COLLATE NOCASE`；创建/重命名时去首尾空白、非空、长度 ≤ 50 字符，重名（不区分大小写）拒绝 | `App/Services/SqliteLibraryStore.cs:60,1779-1794` |

#### 3.2.5 `tags`（标签字典）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `id` | INTEGER | 是 | 自增 | `PRIMARY KEY AUTOINCREMENT` | `App/Services/SqliteLibraryStore.cs:63` |
| `name` | TEXT | 是 | 无 | `UNIQUE COLLATE NOCASE`；去首尾空白、非空、长度 ≤ 50 字符，重名拒绝 | `App/Services/SqliteLibraryStore.cs:64,1762-1777` |
| `group_id` | INTEGER | 否 | NULL | `REFERENCES tag_groups(id) ON DELETE SET NULL`；一个标签最多属于一个分组；旧库缺失该列时迁移补加（§3.5） | `App/Services/SqliteLibraryStore.cs:65,201-234` |

写入语义：删除分组前显式 `UPDATE tags SET group_id = NULL WHERE group_id = @id` 再删分组（同一事务，不依赖外键是否生效）；`App/Services/SqliteLibraryStore.cs:1187-1205`。删除标签只删 `tags` 行，`media_tags` 关联靠外键级联（`1053-1062`，`67-71`）；分组不存在时拒绝把标签挂到该分组（`1236-1254`）。

#### 3.2.6 `media_tags`（媒体—标签关联）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `media_id` | INTEGER | 是 | 无 | `REFERENCES media(id) ON DELETE CASCADE`；复合主键第 1 列 | `App/Services/SqliteLibraryStore.cs:68,70` |
| `tag_id` | INTEGER | 是 | 无 | `REFERENCES tags(id) ON DELETE CASCADE`；复合主键第 2 列 | `App/Services/SqliteLibraryStore.cs:69-70` |

写入语义：批量添加用 `INSERT OR IGNORE INTO media_tags (media_id, tag_id) SELECT id, @tagId FROM media WHERE id IN (…)`（同一事务、按 900 个参数分块）；`App/Services/SqliteLibraryStore.cs:14,1310-1347`。移除用 `DELETE FROM media_tags WHERE tag_id = @tagId AND media_id IN (…)`（`1369-1391`）。

#### 3.2.7 `media_markers`（视频进度标记）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `id` | INTEGER | 是 | 自增 | `PRIMARY KEY AUTOINCREMENT` | `App/Services/SqliteLibraryStore.cs:73` |
| `media_id` | INTEGER | 是 | 无 | `REFERENCES media(id) ON DELETE CASCADE` | `App/Services/SqliteLibraryStore.cs:74` |
| `position_ms` | INTEGER | 是 | 无 | `CHECK (position_ms >= 0)`；从视频开头算起的毫秒 | `App/Services/SqliteLibraryStore.cs:75,1542-1545` |
| `note` | TEXT | 是 | `''` | 备注；写入前 `Trim()` 并截断到 200 字符；空字符串表示只记录时间点 | `App/Services/SqliteLibraryStore.cs:76,1547,1593`；`App/Models/MediaMarker.cs:10,27-32` |
| `created_at` | TEXT | 是 | 无 | 创建时间，UTC ISO 8601 `"O"` 格式（`DateTimeOffset.UtcNow`） | `App/Services/SqliteLibraryStore.cs:77,1548,1560` |

读取按 `ORDER BY position_ms, id`（`App/Services/SqliteLibraryStore.cs:1499-1503`）。

#### 3.2.8 `folder_order`（顶层文件夹手动顺序）

| 列名 | 类型 | NOT NULL | 默认值 | 约束 / 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `folder` | TEXT | 是（PRIMARY KEY 隐含） | 无 | `PRIMARY KEY COLLATE NOCASE`；顶层文件夹相对资源库根目录的路径（不含子文件夹） | `App/Services/SqliteLibraryStore.cs:80`；`docs/ARCHITECTURE.md:445-448,468` |
| `position` | INTEGER | 是 | 无 | 0 在最上面（越小越靠前） | `App/Services/SqliteLibraryStore.cs:81`；`App/Services/SqliteLibraryStore.cs:832-840` |

写入语义：保存时在事务内先 `DELETE FROM folder_order`，再按去重（不区分大小写）后的列表顺序插入 `position = 0,1,2,…`，并同时写入 `library_info.folder_sort_mode`；`App/Services/SqliteLibraryStore.cs:801-858`。读取 `SELECT folder FROM folder_order ORDER BY position, folder`；`App/Services/SqliteLibraryStore.cs:776-786`。

### 3.3 索引与隐式表

| 名称 | 定义 | 源码依据 |
| --- | --- | --- |
| `ix_media_folder` | `ON media(location_kind, folder)` | `App/Services/SqliteLibraryStore.cs:83` |
| `ix_media_rating` | `ON media(rating)` | `App/Services/SqliteLibraryStore.cs:84` |
| `ix_media_kind` | `ON media(kind)` | `App/Services/SqliteLibraryStore.cs:85` |
| `ix_media_tags_tag` | `ON media_tags(tag_id)` | `App/Services/SqliteLibraryStore.cs:86` |
| `ix_media_markers_media` | `ON media_markers(media_id, position_ms)` | `App/Services/SqliteLibraryStore.cs:87` |
| `sqlite_sequence` | SQLite 内部表，由带 `AUTOINCREMENT` 的表（`media`、`tag_groups`、`tags`、`media_markers`）自动创建与维护，不属于业务 schema | `App/Services/SqliteLibraryStore.cs:35,59,63,73` |

### 3.4 时间戳、路径与排序语义约定

- 时间戳写入：`value.ToUniversalTime().ToString("O", CultureInfo.InvariantCulture)`（`App/Services/SqliteLibraryStore.cs:1796-1797`），形如 `2026-12-19T08:30:00.0000000+00:00`（UTC、7 位小数、`+00:00` 偏移）。读取：`DateTimeOffset.Parse(value, CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind)`（`App/Services/SqliteLibraryStore.cs:1799-1800`）。
- 路径/文件夹分隔符：Windows 反斜杠 `\`（由 `Path.GetRelativePath` / `Path.Combine` 在 Windows 上产生）；SQL 中按文件夹前缀过滤时使用 `folder + "\\"` 并用 `ESCAPE '\'` 转义 `\`、`%`、`_`（`App/Services/SqliteLibraryStore.cs:591-595,1670-1674,1757-1760`）。
- 默认排序：非随机排序均为 `ORDER BY <列> <ASC|DESC>, file_name ASC, id ASC`（`App/Services/SqliteLibraryStore.cs:262-268`）；随机排序先按 `media.id ASC` 取回，再用 `Random(seed)` 做 Fisher–Yates 洗牌，同一种子稳定同序（同文件 `254-258,280-299`）。
- 筛选组合（`MediaQuery` → WHERE）：`location_kind`（带可选精确 `folder` 或含子文件夹前缀匹配）、`rating = 0`、`rating >= min`、标签（全部/任一）、`file_name LIKE`（不区分大小写，转义通配符）；`App/Services/SqliteLibraryStore.cs:1654-1741`；`App/Models/MediaQuery.cs:41-82`。
- 标签查询按 `name` 排序（`App/Services/SqliteLibraryStore.cs:920-926`）；分组按 `name` 排序（`1074`）；文件夹统计 `GROUP BY location_kind, folder ORDER BY location_kind, folder`（`733-738`）。
- 评分写入范围校验 0–5（`App/Services/SqliteLibraryStore.cs:874-877`）。

### 3.5 `library_info` 版本号与迁移路径

1. **当前格式版本**：`Library.CurrentFormatVersion = 1`（`App/Models/Library.cs:16`），同时用于 `library.json` 的 `formatVersion` 与 `library.db` 的 `library_info.schema_version`。
2. **初始化顺序**（`App/Services/SqliteLibraryStore.cs:140-194`）：
   - 建 `.frameshelf` 目录 → 打开连接 → `PRAGMA journal_mode = WAL` → 执行 `CreateSchemaSql`（全部 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS`，`29-88`）。
   - `EnsureTagGroupColumnAsync`：`PRAGMA table_info(tags)`，若缺少 `group_id` 列则执行 `ALTER TABLE tags ADD COLUMN group_id INTEGER REFERENCES tag_groups(id) ON DELETE SET NULL;`（`201-234`）。
   - 读取 `SELECT value FROM library_info WHERE key = 'schema_version'`。
     - 无该行 → 插入 `('schema_version', '1')` 后返回（新建库路径；旧库缺版本号也会补 1，`160-178`）。
     - 解析失败 → 抛“该资源库的格式版本不受支持。”（`180-183`）。
     - `version > 1` → 抛“该资源库由更新版本的 FrameShelf 创建，无法打开。”（`185-188`）。
     - `version < 1` → 抛“该资源库的格式版本不受支持。”（`190-193`）。
   - `library.json` 的 `formatVersion` 在 `LibraryService.OpenAsync` 中同样校验：只接受 `1`，`> 1` 与 `< 1` 均为拒绝错误（`App/Services/LibraryService.cs:124-132`）。
3. **实际迁移路径**：当前**没有**按版本号逐步执行的迁移脚本（因为只有版本 1）。后加的表/列都以“不提升 `schema_version`、可重复执行”的方式补齐，使旧库能被新版自动补齐并正常读写：
   - `tag_groups` 表与 `tags.group_id` 列：`CREATE TABLE IF NOT EXISTS tag_groups` + 检测缺列后 `ALTER TABLE tags ADD COLUMN group_id …`（`App/Services/SqliteLibraryStore.cs:58-66,196-234`；`docs/ARCHITECTURE.md:466`）。
   - `media_markers` 表：`CREATE TABLE IF NOT EXISTS`（`App/Services/SqliteLibraryStore.cs:72-78`；`docs/ARCHITECTURE.md:467`）。
   - `folder_order` 表与 `library_info.folder_sort_mode`：`CREATE TABLE IF NOT EXISTS`；缺键时按 `name` 处理（`App/Services/SqliteLibraryStore.cs:79-82,767-790`；`docs/ARCHITECTURE.md:468`）。
4. **版本约束**：新实现必须保持“版本 1 + 幂等补表/补列”的现状以兼容读取旧库；若要提升 `schema_version`，必须提供旧库读取/迁移方案并在本契约与夹具中更新，确保新版仍能正确读取全部旧版资源库。兼容方向为**单向**（新版读旧版），不要求旧版回读新版。

---

## 4. 应用级配置 `%LOCALAPPDATA%\FrameShelf\settings.json`

### 4.1 位置、序列化与容错

- 默认路径：`Path.Combine(Environment.GetFolderPath(SpecialFolder.LocalApplicationData), "FrameShelf", "settings.json")`（`App/Services/AppSettingsService.cs:136-140`）。
- JSON 选项：`PropertyNamingPolicy = JsonNamingPolicy.CamelCase`、`WriteIndented = true`；没有自定义转换器、没有 `PropertyNameCaseInsensitive`、默认忽略未知字段（`App/Services/AppSettingsService.cs:24-28`）。**字段名严格为 camelCase**（例如 `windowWidth`、`leftColumnRatio`）。
- 读取（`Load` → `ReadSettings`）：
  - 文件不存在 → 使用 `AppSettings` 默认值（`App/Services/AppSettingsService.cs:142-147`）。
  - 反序列化抛出任何异常，或结果为 `null` → 视为损坏：`MoveToBadFile()` 把原文件改名为 `settings.json.bad`（覆盖已有 `.bad`，失败忽略），并使用默认值（`App/Services/AppSettingsService.cs:50-65,152-155,323-336`）。
    - **Rust 版（2026-12 起收紧）**：只有 JSON 解析失败才视为损坏，改名为 `settings.json.bad-<唯一标识>`（绝不覆盖已有备份）；读取失败（权限、共享冲突等 IO 错误）时文件保持原样，本次会话不保存设置。
  - 读取成功后立即执行 `Sanitize`（见 §4.2 各字段的边界处理），再用 `CopyInto` 把值复制进长期存在的 `_current` 实例（`App/Services/AppSettingsService.cs:64,157,161-225,295-315`）。
- 保存（`Save`）：创建目录 → 序列化 `_current` → 写入同目录临时文件 `.<文件名>.<Guid:N>.tmp` → `File.Move(temp, settings.json, overwrite: true)` 原子替换 → `finally` 清理残余临时文件（`App/Services/AppSettingsService.cs:68-99`）。
- 旧字段写回规则：`leftColumnWidth`、`rightColumnWidth` 标记 `[JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]`，读取时被换算并清空（§4.3），因此**保存时不再写入**这两个字段（`App/Models/AppSettings.cs:38-47`；`App/Services/AppSettingsService.cs:285-286`；测试 `legacy/wpf/tests/FrameShelf.App.Tests/AppSettingsServiceTests.cs:183-212`）。
- 可空字段 `windowLeft`、`windowTop`、`ffmpegPath` 没有 `WhenWritingNull`，为 `null` 时仍会写出 `null`。
- **Rust 版新增字段**（旧版设置缺少时按默认值读取，不影响上述旧字段契约）：
  - `theme`（`light` / `dark`，默认 `dark`）：界面主题。
  - `autoCheckUpdate`（bool，默认 `true`）：启动后自动检查更新。
  - `skippedVersion`（string，可选）：用户跳过的三段式版本号（如 `1.1.0`）；为空/空白时清洗为 `null` 且不写出。
  - `duplicatePictureTolerancePercent`（int，默认 `90`）：查重画面内容相似度容差，合法选项 `{100（完全相同）, 95, 90}`；读取时吸附到不超过该值的最大选项（如 97→95、93→90、120→100），小于 90 时回退到 `90`。

### 4.2 字段清单（共 20 个顶层字段）

| # | JSON 字段 | C# 属性 | 类型 | 默认值 | 读取时边界处理 / 语义 | 源码依据 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `windowWidth` | `WindowWidth` | `double` | `1320` | `double.IsFinite` 时取 `max(value, 800)`，非有限值回退 `1320` | `App/Models/AppSettings.cs:22`；`App/Services/AppSettingsService.cs:163,292-293` |
| 2 | `windowHeight` | `WindowHeight` | `double` | `840` | `double.IsFinite` 时取 `max(value, 500)`，非有限值回退 `840` | `App/Models/AppSettings.cs:24`；`App/Services/AppSettingsService.cs:164,292-293` |
| 3 | `windowLeft` | `WindowLeft` | `double?` | `null` | 非有限值（含 `NaN`/`∞`）→ `null`；其余保留 | `App/Models/AppSettings.cs:26`；`App/Services/AppSettingsService.cs:166,320-321` |
| 4 | `windowTop` | `WindowTop` | `double?` | `null` | 同 `windowLeft` | `App/Models/AppSettings.cs:28`；`App/Services/AppSettingsService.cs:167,320-321` |
| 5 | `windowMaximized` | `WindowMaximized` | `bool` | `false` | 无额外处理 | `App/Models/AppSettings.cs:30` |
| 6 | `leftColumnRatio` | `LeftColumnRatio` | `double` | `260/1296 ≈ 0.20061728395061729` | 与 `rightColumnRatio` 一起经 `ColumnRatios.Normalize`：非有限或 ≤ 0 → 对应默认值；否则夹到 `[0.02, 0.85]`；若两者之和 > `1 - 0.10 = 0.90`，则同时按比例缩小使和 = 0.90 | `App/Models/AppSettings.cs:33`；`App/Models/ColumnRatios.cs:12,18,21,24,31-46,52-53`；`App/Services/AppSettingsService.cs:170-171` |
| 7 | `rightColumnRatio` | `RightColumnRatio` | `double` | `380/1296 ≈ 0.2932098765432099` | 同 `leftColumnRatio` | `App/Models/AppSettings.cs:36`；`App/Models/ColumnRatios.cs:15,31-53`；`App/Services/AppSettingsService.cs:170-171` |
| 8 | `leftColumnWidth` | `LeftColumnWidth` | `double?`（旧版像素字段） | `null`（读到时为旧版写入的正数） | 若存在则换算 `leftColumnRatio = left / max(1, windowWidth - 10)`（`windowWidth` 已先经第 1 行清洗），随后置 `null`，保存时不写；不存在则保持 JSON 中的 `leftColumnRatio` 或默认值 | `App/Models/AppSettings.cs:38-43`；`App/Services/AppSettingsService.cs:169,271-287` |
| 9 | `rightColumnWidth` | `RightColumnWidth` | `double?`（旧版像素字段） | `null` | 若存在则 `rightColumnRatio = right / max(1, windowWidth - 10)`，随后置 `null`，保存时不写 | `App/Models/AppSettings.cs:45-47`；`App/Services/AppSettingsService.cs:280-287` |
| 10 | `duplicatePreviewRatio` | `DuplicatePreviewRatio` | `double` | `0.3134`（常量 `DefaultDuplicatePreviewRatio`） | 有限值夹到 `[0.15, 0.75]`（`MinDuplicatePreviewRatio`/`MaxDuplicatePreviewRatio`），非有限值回退 `0.3134` | `App/Models/AppSettings.cs:14,17,20,53`；`App/Services/AppSettingsService.cs:173-177,289-290` |
| 11 | `duplicateToleranceMs` | `DuplicateToleranceMs` | `long` | `1000`（`±1 秒`） | 经 `DuplicateScanRules.ResolveTolerance` 吸附到选项 `{0, 50, 100, 200, 500, 1000}`（旧版仅为 `{0, 200, 500, 1000}`，Rust 版新增 `50`/`100`）：精确匹配优先，否则取 ≤ 该值的最大选项（如 75→50、300→200、2000→1000）；小于 0 时落到最小选项 `0` | `App/Models/AppSettings.cs:59`；`App/Models/DuplicateScanModels.cs:25`；`App/ViewModels/DuplicateScanRules.cs:18-24,36-50`；`App/Services/AppSettingsService.cs:179-180` |
| 12 | `leftTopRatio` | `LeftTopRatio` | `double` | `0.6` | 有限值夹到 `[0.15, 0.85]`，非有限值回退 `0.6` | `App/Models/AppSettings.cs:62`；`App/Services/AppSettingsService.cs:182,317-318` |
| 13 | `rightTopRatio` | `RightTopRatio` | `double` | `0.6` | 同 `leftTopRatio` | `App/Models/AppSettings.cs:65`；`App/Services/AppSettingsService.cs:183,317-318` |
| 14 | `itemsPerRow` | `ItemsPerRow` | `int` | `5` | 夹到 `[2, 10]`（每行 2–10 个） | `App/Models/AppSettings.cs:67`；`App/Models/BrowseZoom.cs:9-16`；`App/Services/AppSettingsService.cs:184` |
| 15 | `ffmpegPath` | `FfmpegPath` | `string?` | `null` | 旧版：空字符串 `""` → `null`；其它（包括仅空白）保留；使用时若为空则回退从 `PATH` 找 `ffmpeg`。Rust 实现已废弃该字段：读取时忽略、保存时不再写出 | `App/Models/AppSettings.cs:69`；`App/Services/AppSettingsService.cs:186-189`；`App/Services/FfmpegThumbnailGenerator.cs:41-49` |
| 16 | `playbackRate` | `PlaybackRate` | `double` | `1.0` | 经 `PlaybackRates.Normalize` 吸附到 `{0.5, 0.75, 1, 1.25, 1.5, 2}` 中最接近的一档（等距取靠前档）；`NaN`/`∞`/`≤ 0` → `1.0`（如 1.9→2、0.4→0.5） | `App/Models/AppSettings.cs:75`；`App/Models/PlaybackRates.cs:12,15,21-43`；`App/Services/AppSettingsService.cs:191` |
| 17 | `ratingNote` | `RatingNote` | `string` | `""` | 全局唯一评分备注；去首尾空白，长度 ≤ 2000 字符，超出截断；空表示无备注 | `App/Models/AppSettings.cs:77-80`；`App/Models/RatingNoteRules.cs:10,16-21`；`App/Services/AppSettingsService.cs:192` |
| 18 | `thumbnailCacheLimitBytes` | `ThumbnailCacheLimitBytes` | `long` | `1073741824`（1 GiB，`DefaultThumbnailCacheLimitBytes`） | 负数 → 回退默认值 `1073741824`；`0` 保留为“不限制”；正数原样保留 | `App/Models/AppSettings.cs:11,82-87`；`App/Services/AppSettingsService.cs:194-197` |
| 19 | `recentLibraries` | `RecentLibraries` | `RecentLibrary[]` | `[]` | `null` → `[]`；跳过 `null` 项或 `path` 为空/仅空白的项；`name` 为 `null` 时写 `""`；最多保留前 10 项（`MaxRecentLibraries = 10`）。写入时按 `path` 不区分大小写去重后插到最前，`lastOpened = DateTimeOffset.UtcNow`（ISO 8601）；移除时按 `path` 不区分大小写匹配 | `App/Models/AppSettings.cs:89,98-105`；`App/Services/AppSettingsService.cs:16,102-134,199-223` |
| 20 | `dialogSizes` | `DialogSizes` | `Dictionary<string, WindowSize>`（JSON 对象） | `{}` | 字典键不区分大小写；键去首尾空白后必须非空；`width`/`height` 必须为有限数、`> 0` 且 `≤ 100000`（`MaxStoredWindowSize`），否则丢弃该条目；不改写键的大小写。已知键：`duplicateVideos`、`importMedia`、`moveTo`、`tagPicker`（这些 id 写入文件，**不可重命名**） | `App/Models/AppSettings.cs:91-95,108-113`；`App/Services/AppSettingsService.cs:18-19,224,231-264`；`App/Helpers/DialogSizeMemory.cs:11-20` |

`recentLibraries` 元素结构（`App/Models/AppSettings.cs:98-105`）：

| JSON 字段 | 属性 | 类型 | 默认值 | 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `path` | `Path` | `string` | `""` | 资源库根目录绝对路径（`Library.RootPath`）；空白条目读取时丢弃 | `App/Models/AppSettings.cs:100`；`App/Services/AppSettingsService.cs:205-215` |
| `name` | `Name` | `string` | `""` | 资源库名称；`null` 读作 `""` | `App/Models/AppSettings.cs:102`；`App/Services/AppSettingsService.cs:213` |
| `lastOpened` | `LastOpened` | `DateTimeOffset` | `default` | 最近一次打开时间（ISO 8601，写入时 UTC） | `App/Models/AppSettings.cs:104`；`App/Services/AppSettingsService.cs:113` |

`dialogSizes` 元素结构（`App/Models/AppSettings.cs:108-113`）：

| JSON 字段 | 属性 | 类型 | 默认值 | 说明 | 源码依据 |
| --- | --- | --- | --- | --- | --- |
| `width` | `Width` | `double` | 无（`0`） | 弹窗外部宽度，设备无关像素（DIP） | `App/Models/AppSettings.cs:110`；`App/Helpers/DialogSizeMemory.cs:80-96` |
| `height` | `Height` | `double` | 无（`0`） | 弹窗外部高度，设备无关像素（DIP）；打开时再经 `WindowSizeRules.TryClamp` 夹到窗口最小尺寸与工作区之间 | `App/Models/AppSettings.cs:112`；`App/Helpers/DialogSizeMemory.cs:52-68`；`App/Helpers/WindowSizeRules.cs:28-62` |

### 4.3 旧字段换算逻辑（`leftColumnWidth` / `rightColumnWidth`）

源码：`App/Services/AppSettingsService.cs:266-287`；`docs/ARCHITECTURE.md:206`；测试：`legacy/wpf/tests/FrameShelf.App.Tests/AppSettingsServiceTests.cs:183-212`。

1. 先按 §4.2 第 1、2 行清洗 `windowWidth`、`windowHeight`（因此 `windowWidth < 800` 会先变成 `800`）。
2. 计算三栏共享宽度：`shared = max(1, windowWidth - 2 * 5)`，其中 `SplitterWidth = 5`（两条 5 DIP 分隔条；忽略窗口边框）。
3. 若 `leftColumnWidth` 非 `null`：`leftColumnRatio = leftColumnWidth / shared`；否则保留 JSON 中的 `leftColumnRatio`（或默认 `260/1296`）。
4. 若 `rightColumnWidth` 非 `null`：`rightColumnRatio = rightColumnWidth / shared`；否则保留 JSON 中的 `rightColumnRatio`（或默认 `380/1296`）。
5. 把 `leftColumnWidth`、`rightColumnWidth` 置为 `null`。
6. 再执行 `ColumnRatios.Normalize(leftColumnRatio, rightColumnRatio)`（夹取、和为上限 0.90 时等比缩小）。中间栏比例不落盘，始终为 `1 - leftColumnRatio - rightColumnRatio`（`docs/ARCHITECTURE.md:205`；`App/Views/MainWindow.xaml.cs:220-227`）。
7. 保存时两个像素字段因 `[JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]` 不再写出（`App/Models/AppSettings.cs:42-47`）。

示例（与 `tests/fixtures/legacy-settings.json` 对应）：`windowWidth = 1320` → `shared = 1310`；`leftColumnWidth = 300` → `leftColumnRatio = 300/1310 ≈ 0.22900763358778625`；`rightColumnWidth = 420` → `rightColumnRatio = 420/1310 ≈ 0.32061068702290074`。

> 注意：若合法旧文件同时含有 `leftColumnWidth` 与 `leftColumnRatio`，旧实现的换算**覆盖**比例字段（步骤 3、4），这是旧版行为，新实现必须一致。

### 4.4 其他 `settings.json` 相关行为（非字段但影响读写）

- 主窗口几何保存：关闭时若窗口为 `Normal`，保存 `Left/Top/ActualWidth/ActualHeight`；若最大化则保存 `RestoreBounds`；宽度/高度 ≤ 0 时保留旧值；`windowMaximized = (WindowState == Maximized)`（`App/Views/MainWindow.xaml.cs:184-200`）。恢复时宽度/高度夹到窗口 `MinWidth`/`MinHeight` 与主屏工作区之间；`windowLeft`/`windowTop` 均存在且窗口矩形与虚拟屏幕矩形有交集才使用，否则在主屏工作区居中（`App/Views/MainWindow.xaml.cs:151-182,254-266`；主窗口最小尺寸 `MinWidth=900`、`MinHeight=480`，见 `App/Views/MainWindow.xaml:14-15`）。
- 分栏比例保存：用星号权重而非渲染像素，`LeftColumnRatio = LeftColumn.Width.Value / (Left + Middle + Right)`、`RightColumnRatio = Right / total`；总权重 ≤ 0 时不更新（`App/Views/MainWindow.xaml.cs:207-218`）。
- 上下比例：`LeftTopRatio`/`RightTopRatio` 在恢复与持久化时各自夹到 `[0.15, 0.85]`（`App/Views/MainWindow.xaml.cs:13-14,49-50,198-199,229-252`）。
- `dialogSizes` 应用与记录：显示前按 `WindowSizeRules.TryClamp(saved, min, workArea)` 夹取并设置尺寸；关闭时（最大化时取 `RestoreBounds`）再次夹取后写回 `DialogSizes[key]` 并 `Save()`（`App/Helpers/DialogSizeMemory.cs:45-106`）。窗口未声明最小值时的兜底最小尺寸为宽 200、高 150（`App/Helpers/WindowSizeRules.cs:11-14`）。
- 设置保存时机（各功能写入后即保存）：打开资源库后添加最近项并保存（`App/ViewModels/MainViewModel.cs:1374-1375`）；缩放变化（`App/ViewModels/BrowseViewModel.cs:1051-1056`）；倍速变化（`App/ViewModels/PreviewViewModel.cs:824-834`）；查重容差变化（`App/ViewModels/DuplicateVideosDialogViewModel.cs:1000-1010`）；查重预览分隔比例（`App/Services/DialogService.cs:170,199-204`）；弹窗关闭（`App/Helpers/DialogSizeMemory.cs:92-105`）；主窗口关闭（`App/Views/MainWindow.xaml.cs:58-69`）。

---

## 5. 媒体路径规则与丢失文件

### 5.1 库内文件（`media.location_kind = 0`）

- `path`：相对于资源库根目录的路径，由 `Path.GetRelativePath(root, fullPath)` 生成（Windows 上为反斜杠分隔，如 `旅行\2024\a.jpg`）；`App/Models/Library.cs:61-74`；`App/Models/MediaRecord.cs:14-18`；导入时写入 `App/Services/ImportService.cs:276-295,314-347,353-364`。
- `folder`：`Path.GetDirectoryName(StoredPath) ?? string.Empty`；位于资源库根目录时为 `""`（`App/Services/ImportService.cs:113`；测试 `legacy/wpf/tests/FrameShelf.App.Tests/SqliteLibraryStoreTests.cs:855-874`）。
- `file_name`：`Path.GetFileName(StoredPath)`（`App/Services/ImportService.cs:114`）。
- 解析：`Path.Combine(libraryRoot, StoredPath)`（`App/Models/MediaRecord.cs:36-39`）。因此资源库整体移动后仍然有效。
- 导入文件夹：在目标文件夹下重建“源文件夹名 + 相对子路径”（`App/Services/ImportService.cs:353-364`）；来源已在资源库内时直接登记为库内文件、不复制（`276-296`）。
- 目标已有同名文件：若大小相同且修改时间（截断到秒）相同则不传输、直接登记目标文件（剪切模式原文件留在原位）；否则自动找空闲文件名（`App/Services/ImportService.cs:320-330,382-388`）。
- 写入记录时 `imported_at = DateTimeOffset.UtcNow`、`rating = 0`、`size_bytes = 目标文件长度`、`modified_at = 目标文件 LastWriteTimeUtc`（`App/Services/ImportService.cs:108-120`）。

### 5.2 外部引用（`media.location_kind = 1`）

- `path`：绝对路径 `Path.GetFullPath(item.FilePath)`（`App/Services/ImportService.cs:298-310`）。
- `folder`：`Path.GetDirectoryName(StoredPath) ?? ""`（绝对目录，`App/Services/ImportService.cs:113`）。
- 解析：直接返回 `path`（`App/Models/MediaRecord.cs:36-39`）。
- 外部引用不参与移动、重命名（单文件重命名拒绝、批量重命名计入跳过）与文件夹重命名（SQL 仅限 `location_kind = 0`）；`docs/ARCHITECTURE.md:157-158`；`App/Services/SqliteLibraryStore.cs:709-715`。
- 文件夹统计按 `(location_kind, folder)` 分组，外部引用单独归入“外部引用”节点（`App/Services/SqliteLibraryStore.cs:733-738`；`docs/ARCHITECTURE.md:196`）。

### 5.3 路径与唯一性规则

- `UNIQUE (location_kind, path)` 且 `path COLLATE NOCASE`：同一类型下同路径（不区分大小写）只允许一条；`App/Services/SqliteLibraryStore.cs:37,45`。
- 插入冲突忽略：`ON CONFLICT(location_kind, path) DO NOTHING`，被跳过的记录不返回新 id；`App/Services/SqliteLibraryStore.cs:466-470,502-507`。
- 库内路径不允许逃出资源库根（`TryGetRelativePath` 对 `..` 及绝对路径返回 `false`）；`.frameshelf` 目录内的路径被 `ContainsFile`/`ContainsFolder` 排除；`App/Models/Library.cs:45-78`。

### 5.4 丢失文件标记

- **不落盘**：`media` 表没有“丢失”列，也没有额外标记文件；`MediaItemViewModel.IsMissing` 只是运行时界面状态（`App/ViewModels/MediaItemViewModel.cs:72-73,113-120`；`legacy/wpf/README.md:149` 所述数据库表清单中亦无丢失表）。
- 判定方式：加载/刷新资源库后，`BrowseViewModel.MarkMissingAsync` 在工作线程中按 48 条一批对每个文件执行 `File.Exists`，把不存在的项置 `IsMissing = true`（`App/ViewModels/BrowseViewModel.cs:23,1170-1238`）；每会话对每个 `(location_kind, storedPath)` 只检查一次（`28,1182,1247-1249`），显式刷新时调用 `ClearFileVerification()` 清空（`App/ViewModels/MainViewModel.cs:403`；`App/ViewModels/BrowseViewModel.cs:279`）。
- 界面表现：丢失项保留在数据库中并显示占位样式，可被移出资源库/删除文件夹；其缩略图不显示（`App/ViewModels/MediaItemViewModel.cs:113-120`；`App/Views/BrowseView.xaml:294-355`；丢失项在 `ThumbnailService` 中直接返回 `null`：`App/Services/ThumbnailService.cs:97-100,328-336`）。
- 对于外部引用：原文件被移走同样只体现为 `IsMissing`，记录保留（`docs/ARCHITECTURE.md:157,164`）。

---

## 6. 新实现必须保持不变（冻结项）

1. 目录/文件命名：`.frameshelf/`、`library.json`、`library.db`、`thumbnails/<id>.jpg`（§1；`App/Models/Library.cs:10-13,32-38`、`App/Services/ThumbnailService.cs:361-364`）。
2. `library.json` 三个字段名、类型、默认值与版本语义（§2；`App/Models/LibraryManifest.cs:6-13`、`App/Services/LibraryService.cs:12-16,76-84,124-136`）。
3. SQLite 8 张业务表的表名、列名、类型、NOT NULL、默认值、主键/外键/CHECK/UNIQUE、`COLLATE NOCASE` 与 5 个索引名称与定义（§3.2、§3.3；`App/Services/SqliteLibraryStore.cs:29-88`）。
4. `PRAGMA journal_mode = WAL` 与每连接 `PRAGMA foreign_keys = ON`；`schema_version = '1'` 与 `folder_sort_mode` 的键名、取值、语义（§3.1、§3.5；`App/Services/SqliteLibraryStore.cs:146-150,160-193,767-790,843-855,1641-1643`）。
5. 时间戳格式（UTC ISO 8601 `"O"`）与读写兼容；路径/文件夹使用 Windows 相对/绝对路径与 `folder` 根为空字符串的约定（§3.4、§5；`App/Services/SqliteLibraryStore.cs:1796-1800`、`App/Models/MediaRecord.cs:14-21,36-39`、`App/Services/ImportService.cs:113,276-312`）。
6. 缩略图 JPEG 格式、480 像素框约束、`<id>.jpg` 命名、访问时间写文件、1 GB 默认上限、降到 90% 的清理规则（§1.2；`App/Services/ThumbnailService.cs:19-26,202-204,361-364`、`App/Services/ThumbnailCache.cs:16-23,112-173`、`App/Models/AppSettings.cs:11,87`）。
7. `settings.json` 的 20 个字段名、类型、默认值、清洗边界与旧像素字段换算逻辑；临时文件原子写入与损坏文件改 `.bad-<唯一标识>`（§4；`App/Models/AppSettings.cs:10-113`、`App/Services/AppSettingsService.cs:24-28,50-99,161-287,323-336`）。
8. 丢失状态不写入数据库，由打开/刷新时的文件存在性检查得出（§5.4；`App/ViewModels/MediaItemViewModel.cs:72-73`、`App/ViewModels/BrowseViewModel.cs:1170-1249`）。
9. `rating` 0–5、`kind` 0/1、`location_kind` 0/1、标记备注 ≤ 200 字符、评分备注 ≤ 2000 字符、标签/分组名 ≤ 50 字符等数据值约束（`App/Services/SqliteLibraryStore.cs:36-45,72-78,874-877,1762-1794`、`App/Models/MediaMarker.cs:10,27-32`、`App/Models/RatingNoteRules.cs:10,16-21`）。

## 7. 允许扩展时的兼容原则（单向：新版读取旧版）

> 兼容方向为**单向**（新版读旧版）：尝试读取旧版创建的资源库、`settings.json` 与缩略图缓存；读取成功则使用。读取失败时，只有**确认损坏**（JSON 无法解析、数据库不是 SQLite 或已损坏）才提示用户并在其显式确认后丢弃旧数据（旧资源库 `.frameshelf` 改名为 `.frameshelf.discarded-<时间戳>`，旧设置改名为 `settings.json.bad-<唯一标识>`，绝不覆盖或删除已有备份），基于新版重新创建；IO 错误、数据库被占用、格式版本不受支持等一律原样报错，不丢弃数据。（旧版 WPF 的行为是任何读取失败都改名丢弃，见 §4.1。）不要求旧版 WPF 能打开或读取新版数据。

1. **新增 SQLite 列**：必须可空或带默认值，并写进 `CREATE TABLE IF NOT EXISTS` 的新库建表语句；对旧库用幂等补列（`PRAGMA table_info(...)` 检查后 `ALTER TABLE ... ADD COLUMN`，如 `tags.group_id` 的做法 `App/Services/SqliteLibraryStore.cs:201-234`），**不提升或最后才提升 `schema_version`**；新增列不得改变既有列语义或破坏新版对旧库的读取。
2. **新增 SQLite 表 / 索引**：只用 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS`（与 `tag_groups`、`media_markers`、`folder_order` 相同，见 `App/Services/SqliteLibraryStore.cs:58-88`），不提升 `schema_version`；新版读取旧库时忽略并保留未知表/索引。
3. **不得修改旧列语义或复用旧列名**：不得重命名已存在的 `dialogSizes` 键（`duplicateVideos`/`importMedia`/`moveTo`/`tagPicker`，`App/Helpers/DialogSizeMemory.cs:11-20`）及 `library_info` 既有键（`App/Services/SqliteLibraryStore.cs:17-20`）；不得改变 `folder_order.position` 升序（`App/Services/SqliteLibraryStore.cs:776-786`）、`media_metadata` 空行语义（`App/Services/VideoDurationReader.cs:9-23`）、`media_markers.position_ms` 单位（毫秒，`App/Models/MediaMarker.cs:16-17`）等。
4. **新增 `settings.json` 字段**：提供合理默认值并保证缺失时按默认值工作，不影响读取旧版 `settings.json`；不得删除/改名既有字段（`App/Models/AppSettings.cs`；`App/Services/AppSettingsService.cs:295-315`），`leftColumnWidth`/`rightColumnWidth` 继续保持“读入换算、保存不写”（`App/Models/AppSettings.cs:38-47`、`App/Services/AppSettingsService.cs:271-287`）。
5. **新增 `library.json` 字段**：只能追加可选字段（缺失有默认值）；不改 `formatVersion` 语义（`App/Models/Library.cs:16`、`App/Services/LibraryService.cs:124-132`）；若未来必须提升 `formatVersion`，需保证新版仍能识别并读取旧版 `formatVersion = 1` 的资源库（通过迁移或按版本分支读取）。
6. **未知内容不破坏**：`library_info` 中的未知键、`settings.json` 中的未知 JSON 字段、`thumbnails/` 中的未知/残留文件应忽略而非删除（`App/Services/SqliteLibraryStore.cs:767-790,843-855`；`App/Services/AppSettingsService.cs:142-158`；`App/Services/ThumbnailCache.cs:183-205` 仅枚举 `.jpg`）；`library.db` 中未知表/索引同样保留。
7. **写入格式约定**：新实现写出的 `library.db`（显式列名、时间格式、外键行为；`App/Services/SqliteLibraryStore.cs:466-470,1452-1466,1796-1800`）、`library.json`（camelCase、缩进，`App/Services/LibraryService.cs:12-16,83-84`）、`settings.json`（camelCase、缩进、可空字段输出，`App/Services/AppSettingsService.cs:24-28,81-83`）仍遵循上述字段契约写入；但验收门禁只要求**旧版生成 → 新版读取**的单向兼容，不要求旧版 WPF 回读新版写入结果。

## 8. 待确认与文档差异

1. **`library_info` 的键**：`docs/ARCHITECTURE.md:461` 写“`library_info` 保存 `schema_version`、资源库名称和创建时间”，但源码中名称与创建时间在 `library.json`（`App/Models/LibraryManifest.cs:6-13`），`SqliteLibraryStore` 只读写 `schema_version` 与 `folder_sort_mode`（`App/Services/SqliteLibraryStore.cs:160-194,767-790,843-855`）。**以实现为准**；文档待修正。是否曾有更早版本写入其它 `library_info` 键无法从当前源码确认，建议新实现保留未知键。
2. **ffmpeg 缩略图字节格式**：`FfmpegThumbnailGenerator` 对 `.tmp` 目标使用 `-f image2 -update 1`（`App/Services/FfmpegThumbnailGenerator.cs:79-84`），预期输出 JPEG/MJPEG 单帧，但未在旧版自动化测试中验证文件魔数；生成夹具后需确认 `thumbnails/<id>.jpg` 均为 JPEG（`FF D8 FF`）。
3. **`docs/ARCHITECTURE.md` 中 schema 说明与实现**：除上述 `library_info` 键外，`media`、`media_metadata` 等 DDL 与 `SqliteLibraryStore.cs:29-88` 完全一致；`docs/ARCHITECTURE.md:466-468` 关于“不提升 `schema_version`”的说明与源码一致（源码没有版本号提升代码）。
4. **`settings.json` 的 `properties` 缺失/为 `null` 行为**：旧版依靠 `System.Text.Json` 默认行为（缺少字段保留类初始化默认值；非可空值类型收到 `null` 会抛异常并走 `.bad` 损坏路径）。新实现若用不同 JSON 库，需显式对齐“缺失=默认值、类型错误或整体非法=按损坏处理”的语义；具体边界值（如 `itemsPerRow: null`）旧版测试未覆盖，属待确认行为。
5. **`library.json` 中 `createdAt` 缺省值**：类默认是 `default(DateTimeOffset)`，旧版只在创建时写入；打开旧文件时若缺失该字段不会报错（使用默认值）。新实现应容忍缺失。
6. **“文件被修改后重新提取元数据”的实现差异**：`docs/ARCHITECTURE.md:165` 写“大小或修改时间变化后，重新提取元数据并生成缩略图”，但归档源码中缩略图仅按 `IsFresh` 的 mtime 比较重新生成（`App/Services/ThumbnailService.cs:341-359`）；`UpdateFileStateAsync`（`App/Services/SqliteLibraryStore.cs:609-635`）在应用代码中**没有调用点**（仅测试调用），`DetailViewModel` 也只在 `media_metadata` 无行时提取（`App/ViewModels/DetailViewModel.cs:356-371`），已有元数据行不会因文件变化失效。新实现按旧版实际行为对齐还是补齐该描述，**待确认**（不影响数据库字段契约）。
