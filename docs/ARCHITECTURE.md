# 架构设计

## 1. 总体结构

FrameShelf 采用 WPF + MVVM，按“视图 → ViewModel → 服务 → 系统/存储”分层：

```text
Views (XAML)
   │ 数据绑定 / 命令
ViewModels
   │ 调用接口
Services
   ├─ 文件扫描
   ├─ 缩略图（Shell / ffmpeg / 缓存）
   ├─ 元数据（MediaInfo）
   ├─ 播放（LibVLCSharp）
   └─ 存储（SQLite）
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
| `Models/` | 领域模型，如 `MediaItem`、`MediaKind`、后续的 `MediaMetadata`、`Rating`、`Tag` |
| `Services/` | 系统能力封装：扫描、缩略图、元数据、播放、数据库 |
| `ViewModels/` | 页面状态、命令、筛选逻辑、异步任务编排 |
| `Views/` | 窗口与页面，尽量只保留布局和少量交互代码 |
| `Controls/` | 可复用的自定义控件（缩略图卡片、星级评分、标签输入等） |
| `Converters/` | XAML 值转换器（布尔到可见性、时间格式化等） |
| `Helpers/` | 路径、格式、并发、P/Invoke 等工具 |
| `Themes/` | 颜色、字体、样式和控件模板 |
| `Assets/` | 图标、占位图等随应用发布的资源 |

## 3. 关键流程

### 3.1 文件夹扫描

1. 用户通过 `OpenFolderDialog` 选择文件夹。
2. `IFolderScanner` 在后台线程枚举文件，按扩展名分类为图片或视频。
3. 返回 `MediaItem` 列表，绑定到 `MainViewModel.Items`。

当前实现为非递归、单层扫描。后续可增加“包含子文件夹”开关，并为超大目录加入流式增量加载。

扩展名白名单维护在 `FolderScanner`：

- 图片：`jpg/jpeg/jfif/png/gif/bmp/webp/tif/tiff/avif/heic/heif`
- 视频：`mp4/m4v/mkv/avi/mov/wmv/flv/webm/mpg/mpeg/ts/m2ts/3gp/ogv`

### 3.2 缩略图流水线（规划）

优先级：**Windows Shell → ffmpeg → 占位图**。

1. 以文件路径 + 文件大小 + 最后修改时间生成缓存键。
2. 查询本地缩略图缓存 `%LOCALAPPDATA%\FrameShelf\thumbnails`。
3. 未命中时调用 Windows Shell 缩略图接口（推荐 `IShellItemImageFactory` 或 `IThumbnailCache`），可复用系统已安装的解码器。
4. Shell 返回失败/空白时，视频调用 ffmpeg 截取一帧：
   ```text
   ffmpeg -ss 00:00:01 -i "<input>" -frames:v 1 -vf "scale=480:-1" "<cache>.jpg"
   ```
   图片则可用 SkiaSharp 解码并缩放。
5. 生成的缩略图写入缓存，并在 UI 中按需加载。

实现时使用有界并发队列 + 取消令牌；滚动离开可视区域的请求应被取消或降级。

### 3.3 元数据（MediaInfo）

- 使用 `MediaInfo.Wrapper.Core` 的异步分析接口，避免 UI 线程阻塞。
- 写入模型 `MediaMetadata`：宽、高、时长、视频编码、音频编码、码率、帧率等。
- 选中项时按需加载，并缓存结果（内存 + 数据库可选）。
- 图片的宽高也可由 SkiaSharp 快速读取。

> 系统未安装 MediaInfo CLI 不影响运行，原生库由 NuGet 包带入输出目录。

### 3.4 预览与播放（规划）

- 图片：SkiaSharp 解码，按面板尺寸生成预览位图，避免直接加载超大原图。
- 视频：`LibVLCSharp.WPF` 的 `VideoView` + 单例 `LibVLC` 实例；切换选中项时复用播放器，停止并释放媒体。
- 注意 WPF 的 airspace 限制：原生视频窗口之上叠加 WPF 控件需使用 `VideoView` 的前景层方案。
- 侧边栏不可见或切换选择时暂停播放，避免后台占用解码资源。

### 3.5 评分与标签（规划）

- 评分：0–5 星，0 表示未评分。
- 标签：多对多；支持新建、删除、按标签筛选。
- 数据库位于 `%LOCALAPPDATA%\FrameShelf\library.db`。
- 建议所有写操作通过 `ILibraryStore`，使用参数化 SQL；批量更新放在事务中。

### 3.6 打开默认程序

双击列表项时调用：

```csharp
Process.Start(new ProcessStartInfo(item.FilePath) { UseShellExecute = true });
```

仅对存在的文件执行，并捕获异常提示用户。

## 4. SQLite Schema（草案）

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS media (
    path        TEXT PRIMARY KEY,
    rating      INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
    updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tags (
    id    INTEGER PRIMARY KEY AUTOINCREMENT,
    name  TEXT NOT NULL UNIQUE COLLATE NOCASE
);

CREATE TABLE IF NOT EXISTS media_tags (
    media_path TEXT NOT NULL REFERENCES media(path) ON DELETE CASCADE,
    tag_id     INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (media_path, tag_id)
);

CREATE INDEX IF NOT EXISTS ix_media_rating ON media(rating);
CREATE INDEX IF NOT EXISTS ix_media_tags_tag ON media_tags(tag_id);
```

说明：

- 以绝对路径作为媒体主键，文件移动/重命名后需要重新关联（后续可增加文件指纹）。
- `updated_at` 使用 ISO 8601 UTC 字符串。
- 仅对用户打过评分/标签的文件写入 `media` 行，避免首次扫描时写入大量空记录。

## 5. 线程与性能

- 所有磁盘 IO、ffmpeg 调用、MediaInfo 分析均在后台执行。
- UI 更新回到 Dispatcher；批量添加项时避免逐项刷新造成卡顿。
- 大目录：缩略图懒加载、可视区域优先、虚拟化面板、请求取消。
- ffmpeg 进程设置超时并支持取消；限制并发数（例如 2–4）。
- 缩略图缓存设置容量上限与清理策略。

## 6. 依赖与目标框架

- 目标框架：`net10.0-windows10.0.19041.0`。
- SkiaSharp.Views.WPF 4.x 要求 Windows 10 build 19041 及以上。
- NuGet 版本集中在 `Directory.Packages.props`，避免各项目版本漂移。
- `global.json` 固定 SDK 主版本，允许 `latestFeature` 滚动。

## 7. 待确认的设计点

- 扫描是否默认递归子文件夹。
- ffmpeg 的发现方式：`PATH`、设置项指定路径，或随应用分发。
- 大文件图片预览的内存上限。
- 评分/标签是否需要导出、备份与迁移。
- 是否需要监视文件夹变化（`FileSystemWatcher`）实现自动刷新。
