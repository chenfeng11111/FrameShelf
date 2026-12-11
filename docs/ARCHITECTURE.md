# 架构设计

## 1. 总体结构

FrameShelf 采用 WPF + MVVM，按“视图 → ViewModel → 服务 → 系统/存储”分层：

```text
Views (XAML)
   │ 数据绑定 / 命令
ViewModels
   │ 调用接口
Services
   ├─ 资源库（创建 / 打开 / 目录布局）
   ├─ 导入（复制 / 引用）
   ├─ 存储（SQLite，位于资源库内）
   ├─ 缩略图（Shell / ffmpeg / 库内缓存）
   ├─ 元数据（MediaInfo）
   └─ 播放（LibVLCSharp）
Models
```

当前为单项目结构（`src/FrameShelf.App`），规模增大后可拆分为：

- `FrameShelf.Core`：模型、接口、纯逻辑（无 WPF 依赖）
- `FrameShelf.Infrastructure`：MediaInfo、ffmpeg、SQLite、Shell 等实现
- `FrameShelf.App`：WPF 视图与 ViewModel
- 测试项目：`FrameShelf.Core.Tests` / `FrameShelf.Infrastructure.Tests`

## 2. 目录职责

| 目录 | 职责 |
| --- | --- |
| `Models/` | 领域模型，如 `MediaItem`、`MediaKind`，后续的 `Library`、`ImportOptions`、`MediaMetadata`、`Tag` |
| `Services/` | 系统能力封装：资源库、导入、数据库、缩略图、元数据、播放 |
| `ViewModels/` | 页面状态、命令、筛选逻辑、异步任务编排 |
| `Views/` | 窗口与页面，尽量只保留布局和少量交互代码 |
| `Controls/` | 可复用的自定义控件（缩略图卡片、星级评分、标签选择器等） |
| `Converters/` | XAML 值转换器（布尔到可见性、时间格式化等） |
| `Helpers/` | 路径、格式、并发、P/Invoke 等工具 |
| `Themes/` | 颜色、字体、样式和控件模板 |
| `Assets/` | 图标、占位图等随应用发布的资源 |

## 3. 资源库

### 3.1 概念与规则

- **资源库**是用户在一个指定文件夹下创建的媒体集合，一个资源库对应一个文件夹。
- **只有导入过的媒体才能查看**。资源库不会把文件夹里的文件自动当作内容，图片和视频必须先导入（复制或引用）登记到库中，才会出现在浏览区。
- **数据随库存放**。SQLite 数据库、元数据、缩略图都放在资源库文件夹内；复制导入的媒体也在其中，这样的资源库可以整体备份或移动。引用导入的媒体留在原位置，不随资源库移动。
- **相关文件默认隐藏**。库数据放在隐藏目录里，用户在资源库文件夹中只会看到媒体文件。
- 浏览、筛选、排序都基于数据库，而不是实时扫描磁盘。
- 一次只打开一个资源库；应用级配置不属于资源库。

### 3.2 文件夹布局

```text
<资源库文件夹>/
├─ .frameshelf/              # 隐藏目录，资源库的全部数据
│  ├─ library.json           # 库标识：名称、格式版本、创建时间
│  ├─ library.db             # SQLite：媒体条目、元数据、标签、评分
│  ├─ library.db-wal         # WAL 模式的附属文件（-wal、-shm）
│  └─ thumbnails/            # 缩略图缓存
├─ 旅行/                     # 复制导入的媒体，按文件夹组织
│  └─ IMG_0001.jpg
└─ clip.mp4
```

- `.frameshelf` 目录默认带 Windows 隐藏属性，其中的数据文件随目录一起不可见；应用内的文件夹树和导入扫描都跳过它。
- 文件夹中存在 `.frameshelf/library.json` 即视为资源库。
- 隐藏的只有资源库数据，媒体文件本身不隐藏。
- 应用级配置（窗口尺寸、分栏位置、缩放级别、最近打开的资源库、ffmpeg 路径、日志）存放在 `%LOCALAPPDATA%\FrameShelf\`，不写入资源库。

### 3.3 创建与打开

创建：

1. 用户选择目标文件夹并填写资源库名称。
2. 在该文件夹下创建 `.frameshelf` 目录，写入 `library.json`。
3. 初始化 `library.db`：建表并记录格式版本。
4. 文件夹中已有的媒体不会自动入库，需要用户导入。

打开：

1. 用户选择资源库文件夹，或从“最近打开”中选择。
2. 校验 `library.json` 与数据库格式版本，必要时执行迁移。
3. 读取媒体条目，核对文件是否存在，标记丢失条目。

### 3.4 导入

导入时由用户选择媒体文件的处理方式：

| 方式 | 文件位置 | 库中记录 | 特点 |
| --- | --- | --- | --- |
| 复制到资源库 | 复制到资源库文件夹内 | 相对资源库根目录的路径 | 资源库自包含、可移动；占用额外空间 |
| 剪切到资源库 | 移动到资源库文件夹内，原文件从原位置移除 | 相对资源库根目录的路径 | 不占用额外空间；原位置的文件被删除，不可撤销 |
| 仅引用 | 留在原位置 | 绝对路径 | 不占额外空间；原文件移动或删除后条目失效 |

流程：

1. 用户选择文件或文件夹，`IFolderScanner` 枚举候选媒体。
2. 用户选择导入方式；复制与剪切方式还要确定目标文件夹。剪切方式在开始前需要二次确认。
3. 复制与剪切方式在后台传输文件，报告进度并支持取消。
4. 批量写入 `media` 表（事务），随后排队生成缩略图、提取元数据。

目标路径规则（复制与剪切方式）：

- 导入文件夹：把该文件夹及其子目录结构重建到资源库根目录下。
- 导入单个文件：放入资源库根目录，或用户在文件夹树中选中的文件夹。
- 来源已在资源库文件夹内：不需要传输，直接登记为库内文件。

重复与冲突：

- 同一路径已入库时跳过。
- 复制或剪切时目标已存在：大小与修改时间相同则不传输，直接登记目标文件（剪切方式下原文件保留在原位置）；否则自动重命名后入库。
- 剪切方式只通过移动文件来移除原文件：移动失败时原文件保持不变。导入完成后，来源目录中已经变空的文件夹会被删除，仍含其他文件的文件夹保留。

### 3.5 整理文件夹

- 文件夹树显示资源库文件夹内的所有目录，层级由目录结构决定；同一层的文件夹始终按名称字母排序，没有媒体的空文件夹也会显示。
- 打开资源库时文件夹树默认全部折叠；用户展开的状态在刷新（导入、删除、移动等）后保留，被选中文件夹的上级路径会自动展开。
- 选中文件夹时浏览区只显示该文件夹直接包含的媒体，不递归包含子文件夹；子文件夹在树中是独立节点，需要单独选中。文件树上每个文件夹的计数也只统计该文件夹直接包含的媒体。
- 「新建文件夹」在选中的库内文件夹（或库根）下创建目录。名称不能为空、不能包含 `\ / : * ? " < > |`、不能与已有的文件或文件夹同名。
- 「移动到…」（工具栏按钮或 Ctrl+M）把选中的库内文件移动到目标文件夹并更新记录；目标已有同名文件时自动重命名，数据库更新失败时把文件移回原处。
- 「重命名…」（工具栏按钮或 F2）只修改文件名，扩展名保持不变，同时重命名磁盘文件并更新记录。目标已有同名文件时提示“已存在”，不自动改名；输入为空、包含非法字符、使用 Windows 保留名称（如 `CON`）或名称过长时拒绝。
- 「删除文件夹」（文件夹树标题栏按钮或 Delete）把选中的库内文件夹连同其中的所有文件和子文件夹移入回收站，并删除这些媒体的记录及其缩略图缓存；删除前提示受影响的媒体数。资源库根目录、外部引用和数据目录不能删除。
- 删除文件夹时先删除磁盘上的文件夹，再删除记录：记录删除失败时条目保留并标记为丢失；文件夹删除失败（文件被占用等）时不改动记录。
- 外部引用的文件保留在原位置，不参与移动或重命名，移动时只计入“跳过”，重命名时直接提示不能修改。
- 移动或重命名前先停止预览播放，避免文件被占用；重命名时磁盘文件已经改名但记录更新失败，会把文件改回原名。

### 3.6 移出与文件变化

- **移出资源库**：库内文件删除物理文件并删除条目（建议移入回收站）；引用文件只删除条目，不动原文件。
- **文件丢失**：条目保留并标记为“丢失”，在浏览区以占位样式显示，可从库中移除。
- **文件被修改**：大小或修改时间变化后，重新提取元数据并生成缩略图。

## 4. 界面布局

界面分为左、中、右三栏，左栏和右栏再各分为上下两个区域：

```text
工具栏：资源库名称 · 新建 / 打开 · 导入

左栏
  上：资源库文件夹（文件夹树）
  下：标签管理（标签列表）
中栏
  资源浏览
    工具条：搜索 · 排序 · 评分筛选 · 标签筛选 · 缩放
    缩略图网格（每行 3–10 个文件）
右栏
  上：预览 / 播放（图片大图 / 视频播放）
  下：元数据 · 标签 · 评分

状态栏：条目数 · 导入进度 · 提示
```

| 区域 | 内容 | 主要交互 |
| --- | --- | --- |
| 左上 · 资源库文件夹 | 资源库内的文件夹层级（含空文件夹），按名称字母排序，默认折叠 | 点击筛选（仅该文件夹的媒体，不含子文件夹）、展开与折叠、新建子文件夹、删除文件夹 |
| 左下 · 标签管理 | 全部标签及各自的媒体数量 | 新建、重命名、删除 |
| 中间 · 资源浏览 | 工具条（搜索、排序、评分筛选、标签筛选、缩放）与缩略图网格 | 单选预览、多选批量操作、方向键导航、双击用默认程序打开、F2 重命名、调整缩放 |
| 右上 · 预览 / 播放 | 图片大图（SkiaSharp）、视频播放器（LibVLCSharp） | 缩放与适应、播放与暂停、进度（点击进度条任意位置即可跳转）、音量 |
| 右下 · 元数据 · 标签 · 评分 | 文件信息与视频/图片信息左右分列；当前媒体的标签和 0–5 星评分 | 从已有标签中勾选、设置评分 |

- 文件夹树由资源库内的目录结构决定，计数来自已入库的媒体，只统计文件夹直接包含的文件；引用方式导入的文件归在“外部引用”节点下，按原文件夹层级展示。
- 新建、打开与切换资源库的入口放在工具栏；切换资源库时，文件夹树、标签列表和浏览区整体刷新，并停止播放。
- 尚未打开资源库时，中间区域显示“新建资源库 / 打开资源库”入口；资源库为空时提示导入媒体。

### 4.1 分栏与拖动

- 三栏之间、左栏上下、右栏上下各有一个 `GridSplitter`，所有区域的大小都可以拖动调整。
- 默认宽度约 260 / 自适应 / 380，左栏与右栏的上下区域按 6:4 分配；只保留防止区域被完全折叠的最小尺寸。
- 窗口缩放时，中间栏随窗口伸缩，左右栏保持拖动后的宽度，上下区域按比例伸缩。
- 窗口尺寸与分栏位置属于界面偏好，保存在应用级配置中，下次启动恢复。

### 4.2 资源浏览的缩放

- 缩放以“每行显示的文件数”为刻度：最小一行 10 个，最大一行 3 个，默认一行 5 个。
- 入口是浏览区工具条的滑块，另支持 Ctrl + 鼠标滚轮。
- 卡片宽度等于中间栏可用宽度除以每行数量，上限为缩略图宽度（480 像素），避免放大后模糊。
- 缩放只改变每行数量和卡片大小，不改变筛选、排序和选中项；缩放后保持滚动位置不跳回顶部。
- 缩放级别属于界面偏好，保存在应用级配置中。

### 4.3 筛选

- 评分筛选与标签筛选位于浏览区工具条，与文件夹树、搜索关键字、排序组合生效，不同维度之间是“且”的关系。
- 评分筛选：不限 / 仅未评分 / N 星及以上（N 取 1–5）。
- 标签筛选：从标签管理中已有的标签里多选；选中多个时默认“同时满足”，可切换为“满足任一”。
- 工具条显示当前筛选条件和结果数量，可一键清除；没有匹配结果时显示“没有符合筛选条件的媒体”。

### 4.4 标签

- 标签是资源库级的字典，只能在左下「标签管理」中新建。给文件标标签时只能从已有标签中选择，不能随手创建。
- 一个文件可以有多个标签。在右下详情区勾选或取消；多选文件时可一次设置。
- 重命名标签时检查重名（不区分大小写）。删除标签会同时移除所有文件上的该标签，操作前提示受影响的文件数。
- 标签列表显示每个标签的媒体数量；还没有标签时，详情区的标签区域提示“请先在标签管理中添加标签”。

## 5. 关键流程

### 5.1 从扫描到导入

`IFolderScanner` 仍按扩展名枚举图片与视频，职责从“浏览目录”变为“为导入提供候选”。浏览区的数据来自数据库查询，查询条件包括文件夹（精确匹配，不含子文件夹）、标签、评分、文件名关键字和排序方式。

扩展名白名单维护在 `FolderScanner`：

- 图片：`jpg/jpeg/jfif/png/gif/bmp/webp/tif/tiff/avif/heic/heif`
- 视频：`mp4/m4v/mkv/avi/mov/wmv/flv/webm/mpg/mpeg/ts/m2ts/3gp/ogv`

### 5.2 缩略图流水线

优先级：**Windows Shell → ffmpeg（视频）/ SkiaSharp（图片）→ 占位图**。

1. 缓存位于资源库的 `.frameshelf/thumbnails/<媒体 id>.jpg`；媒体文件的最后修改时间晚于缩略图时重新生成。
2. 未命中时先向 Windows Shell 请求已缓存的缩略图（`IShellItemImageFactory`，`SIIGBF_THUMBNAILONLY`），没有时再让 Shell 用系统已安装的解码器提取；请求在专用的 STA 线程上执行。
3. Shell 返回失败或只有文件类型图标时，视频调用 ffmpeg 截取一帧：
   ```text
   ffmpeg -hide_banner -loglevel error -y -ss 1 -i "<input>" -frames:v 1 -vf "scale='min(480,iw)':'min(480,ih)':force_original_aspect_ratio=decrease" "<cache>.jpg"
   ```
   图片则用 SkiaSharp 按采样尺寸解码并缩放。
4. 缩略图限制在 480×480 以内（对应最大缩放级别的卡片），先写入临时文件再原子替换，生成失败时不留残留。
5. UI 侧 `ThumbnailLoader` 以 4 路并发加载，按卡片可见性取消请求，并保留约 300 张解码图片的 LRU 缓存。

### 5.3 元数据（MediaInfo）

- 使用 `MediaInfo.Wrapper.Core` 的异步分析接口，避免 UI 线程阻塞。
- 写入模型 `MediaMetadata`：宽、高、时长、视频编码、音频编码、码率、帧率等。
- 结果持久化到资源库的 `media_metadata` 表，内存中只缓存当前显示所需的条目。
- 图片在 MediaInfo 没有给出宽高时，由 SkiaSharp 读取编码头信息。

> 系统未安装 MediaInfo CLI 不影响运行，原生库由 NuGet 包带入输出目录。

### 5.4 预览与播放

- 图片：SkiaSharp 按面板尺寸降采样解码（长边不超过 4096 像素），在 `SKElement` 中按“适应面板”绘制并按 EXIF 方向校正；滚轮缩放（最多 8 倍）、拖动平移，双击在适应与原始尺寸之间切换。
- 视频：`LibVLCSharp.WPF` 的 `VideoView` + 单例 `LibVLC` 与 `MediaPlayer`；切换选中项时停止播放并释放 `Media`，播放器本身复用。
- 选中视频后不自动播放：预览区先显示该视频的缩略图；播放器静音启动、解码出首帧后立即暂停，点击播放后切换为视频画面。启动期间点击播放则取消这次自动暂停。
- 播放控制条（播放/暂停、进度、时间、静音、音量）放在视频区域之外，避免 WPF airspace 限制；点击进度条任意位置即跳转到对应进度，并可接着拖动。
- 切换选择或切换资源库时停止播放，窗口关闭时释放播放器。

### 5.5 评分与标签

- 评分：0–5 星，0 表示未评分。
- 标签：多对多；先在标签管理中创建，再分配给文件，一个文件可有多个标签。
- 评分与标签保存在资源库的 `library.db` 中，随资源库一起迁移。
- 建议所有读写通过 `ILibraryStore`，使用参数化 SQL；批量更新放在事务中。

### 5.6 打开默认程序

双击浏览区列表项时调用：

```csharp
Process.Start(new ProcessStartInfo(item.FilePath) { UseShellExecute = true });
```

仅对存在的文件执行，并捕获异常提示用户。

## 6. SQLite Schema（草案）

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS library_info (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS media (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    location_kind INTEGER NOT NULL CHECK (location_kind IN (0, 1)),  -- 0 库内文件，1 外部引用
    path          TEXT NOT NULL COLLATE NOCASE,  -- 库内：相对资源库根目录；引用：绝对路径
    folder        TEXT NOT NULL COLLATE NOCASE,  -- path 的目录部分；库内根目录为空字符串
    file_name     TEXT NOT NULL,
    kind          INTEGER NOT NULL CHECK (kind IN (0, 1)),  -- 0 图片，1 视频
    size_bytes    INTEGER NOT NULL,
    modified_at   TEXT NOT NULL,  -- 文件最后修改时间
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

CREATE TABLE IF NOT EXISTS tags (
    id    INTEGER PRIMARY KEY AUTOINCREMENT,
    name  TEXT NOT NULL UNIQUE COLLATE NOCASE
);

CREATE TABLE IF NOT EXISTS media_tags (
    media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (media_id, tag_id)
);

CREATE INDEX IF NOT EXISTS ix_media_folder ON media(location_kind, folder);
CREATE INDEX IF NOT EXISTS ix_media_rating ON media(rating);
CREATE INDEX IF NOT EXISTS ix_media_kind ON media(kind);
CREATE INDEX IF NOT EXISTS ix_media_tags_tag ON media_tags(tag_id);
```

说明：

- `media.id` 是条目的稳定标识，缩略图文件名和外键都基于它。
- 库内文件用相对路径，资源库整体移动后仍然有效；外部引用用绝对路径，依赖原文件位置。
- `library_info` 保存 `schema_version`、资源库名称和创建时间；迁移按版本号执行。
- 时间使用 ISO 8601 UTC 字符串。
- 所有导入的媒体都写入 `media` 行；文件丢失或被修改时保留条目，只有用户移出时才删除记录。
- `folder` 是 `path` 的目录部分，文件夹树与按文件夹筛选都基于它，不单独建表。
- `tags` 只由标签管理写入；删除标签时 `media_tags` 中的关联随之级联删除。

## 7. 线程与性能

- 所有磁盘 IO、文件复制、ffmpeg 调用、MediaInfo 分析均在后台执行。
- 导入是长任务：显示进度、支持取消，写库使用批量事务。
- UI 更新回到 Dispatcher；批量添加项时避免逐项刷新造成卡顿。
- 大资源库：浏览区一次性载入当前查询的全部条目，UI 层按行虚拟化（每行卡片数由缩放级别决定）；缩略图懒加载、可视区域优先、请求取消。条目达到十万级后再考虑分页。
- ffmpeg 进程设置超时并支持取消；Shell 缩略图请求在 4 个 STA 线程上并行，兜底生成与 UI 加载合计限制并发数。

## 8. 依赖与目标框架

- 目标框架：`net10.0-windows10.0.19041.0`。
- SkiaSharp.Views.WPF 4.x 要求 Windows 10 build 19041 及以上。
- NuGet 版本集中在 `Directory.Packages.props`，避免各项目版本漂移。
- `global.json` 固定 SDK 主版本，允许 `latestFeature` 滚动。

## 9. 未实现或待确认的设计点

- 是否提供“显示资源库数据文件”的开关。
- ffmpeg 的发现方式：当前从 `PATH` 查找，并支持在应用设置中指定路径；是否随应用分发。
- 大资源库（十万级条目）是否改为分页加载。
- 缩略图缓存的容量上限与清理策略。
- 评分与标签是否需要跨资源库导入导出。
- 是否需要监视文件夹变化（`FileSystemWatcher`）实现自动刷新。
- 创建资源库时，所选文件夹直接作为库根（当前行为），是否需要改为在其下新建子文件夹。
- 复制导入时保留来源目录结构、冲突时自动重命名（当前行为），是否需要做成可选项。
