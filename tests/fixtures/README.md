# 兼容性测试夹具（tests/fixtures）

本目录存放“旧版 WPF 实现生成、新 Rust 实现验证”的数据兼容性夹具，对应：
`docs/RUST_REWRITE_PLAN.md` §1.3 门禁 1–2（`tests/fixtures/legacy-library` + `legacy-settings.json`）与 `docs/DATA_COMPATIBILITY.md`。

当前已提交：

| 路径 | 状态 | 说明 |
| --- | --- | --- |
| `tests/fixtures/legacy-settings.json` | 已提交 | 一份符合旧版 `settings.json` 格式（camelCase、无注释）的代表性配置，含旧字段 `leftColumnWidth` / `rightColumnWidth` |
| `tests/fixtures/legacy-library/` | **待生成** | 必须由归档的 WPF 版本（`legacy/wpf`）实际运行生成后整体加入；**禁止手写或伪造 `library.db`**，也不要用脚本直接 `INSERT` 拼一个假库 |

> 生成夹具时不要把个人真实资源库、个人 `settings.json` 或大体积媒体提交进来；夹具只包含可公开的小样本。

---

## 1. `legacy-library/` 应包含的内容

目标是一个**最小但覆盖数据契约**的资源库（建议总大小控制在 5 MB 以内）。生成后目录结构应类似：

```text
tests/fixtures/legacy-library/
├─ .frameshelf/
│  ├─ library.json                    # formatVersion = 1，name 固定（如“夹具资源库”），createdAt 为真实生成时间
│  ├─ library.db                      # 由 WPF 版本实际写入（WAL 已正常关闭/合并）
│  └─ thumbnails/
│     └─ <media.id>.jpg               # 至少 2–3 张真实生成的缩略图（JPEG 文件头 FF D8 FF）
├─ 2月/
│  └─ IMG_0001.jpg
├─ 10月/
│  └─ IMG_0002.png
├─ 视频/
│  └─ clip.mp4                        # 短小真实视频（1–3 秒即可）
├─ root.jpg                           # 位于资源库根目录（media.folder = ""）
└─ 待整理/                            # 可选：空文件夹（文件夹树应显示无媒体目录）
```

### 1.1 必含数据项（逐条对照）

| 类别 | 夹具中应体现的内容 | 用途 / 对应契约 |
| --- | --- | --- |
| 文件夹 | 至少 2 个顶层文件夹（建议含 `2月`、`10月` 以覆盖自然排序：`2月` 排在 `10月` 前）；至少 1 个二级子文件夹；至少 1 个空文件夹；至少 1 个根目录媒体（`folder = ''`） | `media.folder` 相对路径、根目录空字符串、文件夹树与自然排序（`docs/ARCHITECTURE.md` §3.5） |
| 顶层手动排序 | 在文件夹树右键对某个顶层文件夹执行「置顶」，并让排序方式停在「手动排序」 | `folder_order`（`folder` + `position`）与 `library_info.folder_sort_mode = 'manual'`（`docs/DATA_COMPATIBILITY.md` §3.2.8） |
| 媒体条目（库内） | 至少 2 张图片（jpg/png 各一，可再加 1 张 gif）+ 2 个视频（mp4）；其中一个视频可以是另一个的短片段/近似副本（时长差在 1 秒内） | `media` 表 `location_kind = 0`、`kind` 0/1、相对 `path`/`folder`/`file_name`、`size_bytes`、`modified_at`/`imported_at` |
| 元数据 | 让至少 1 个视频产生真实 `media_metadata` 行（打开详情或在「时长」排序下等后台索引完成）；图片可无行或仅有宽高 | `media_metadata` 列与 `duration_ms`（`docs/DATA_COMPATIBILITY.md` §3.2.3） |
| 标签与分组 | 至少 2 个分组（如 `题材`、`状态`）与至少 1 个未分组标签（如 `待整理`）；至少 1 个分组含 2 个标签；至少 1 个标签同时分配给 2 个媒体，一个媒体可有多个标签 | `tag_groups`、`tags.group_id`、`media_tags`（复合主键） |
| 评分 | 媒体评分覆盖 `0`（未评分）、中间值（如 `3`）与 `5` | `media.rating` 0–5 约束 |
| 进度标记 | 给同一个视频添加 2 个标记：一个带备注（≤ 200 字），一个备注留空 | `media_markers.position_ms` / `note` / `created_at` |
| 缩略图 | 至少成功生成 2–3 张 `.frameshelf/thumbnails/<id>.jpg`（图片与视频各至少一张），文件扩展名与命名对应 `media.id` | 缩略图路径 `<id>.jpg`、JPEG 格式、旧缓存可被新实现复用（`docs/DATA_COMPATIBILITY.md` §1.2） |
| 丢失文件 | 导入后再把其中 1 个库内媒体文件从磁盘删除（保留数据库记录），或移走外部引用文件（如有） | 验证“丢失状态不落盘、由 `File.Exists` 计算”（`docs/DATA_COMPATIBILITY.md` §5.4） |
| 外部引用（可选） | 如果加入 `location_kind = 1` 的记录，建议在固定目录 `C:\FrameShelfFixtures\external\` 下导入，并在本 README 记录其绝对路径；**路径为绝对路径，换机器后应测试为“丢失”而不是报错** | 外部引用绝对路径语义（`docs/DATA_COMPATIBILITY.md` §5.2） |
| 设置 | 夹具资源库本身不带配置；应用级配置使用同目录 `legacy-settings.json`，由测试复制/加载 | `settings.json` 兼容（见 §3） |

### 1.2 体积与可重复性建议

- 图片使用几十 KB 的小图；视频用 1–3 秒的测试片段（例如 ffmpeg 测试源，或 `legacy/wpf/tests/FrameShelf.App.Tests/TestGif.cs` 的同类小样本），不要提交大文件。
- 夹具名称建议固定为 `夹具资源库`（写入 `library.json.name` 与 `library.db` 无关；库名不存数据库）。
- 关闭 WPF 应用后再复制目录：正常退出会 checkpoint WAL。若目录下仍有 `library.db-wal` / `library.db-shm`，必须与 `library.db` 一起复制；否则先用只读方式打开副本并执行 `PRAGMA wal_checkpoint(TRUNCATE);` 再复制 `library.db`（**只对副本操作，不要手改夹具库内容**）。
- 复制后核对 `.frameshelf` 是否保持隐藏属性（Git 不需要该属性，Windows 上由应用尽力设置）。
- 生成后建议同时记录一份校验信息（可直接写在提交说明/测试里）：媒体条数、标签数、分组数、标记数、评分分布、缩略图文件列表与 SHA-256。

---

## 2. 如何用归档的 WPF 版本生成夹具

以下命令均在 `legacy/wpf` 下执行（PowerShell）。归档目录只作为参照基线，**不要修改 `legacy/wpf` 下的源码或测试**。

### 2.1 还原、构建与基线测试

```powershell
cd D:\project\FrameShelf\legacy\wpf
dotnet --version                 # 需要 .NET SDK 10.0.103 或兼容版本（见 global.json）
dotnet restore FrameShelf.sln
dotnet build FrameShelf.sln -c Release
dotnet test FrameShelf.sln -c Release   # 可选：确认归档基线（README 记载 546 个测试）
```

### 2.2 方式 A（推荐）：通过 WPF 界面手工生成

1. 准备临时目录（不要直接在仓库 `tests/fixtures` 里操作，生成完再复制并清理）：
   ```powershell
   $stage = "$env:TEMP\FrameShelfFixtureGen"
   Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
   New-Item -ItemType Directory -Path $stage | Out-Null
   ```
2. 把准备好的小样本媒体放到 `$stage\sources\`（根目录图、图片文件夹、短 mp4 等）。
3. 启动 WPF 应用（无参数；若已有“最近打开”会打开旧库，可点工具栏「新建…」）：
   ```powershell
   dotnet run --project src/FrameShelf.App -c Release
   ```
   或在已 `dotnet build` 后直接运行 `src\FrameShelf.App\bin\Release\net10.0-windows10.0.19041.0\FrameShelf.exe`。
4. 在应用里按 §1.1 逐项操作：
   - 「新建…」→ 选择 `$stage\library` 文件夹 → 名称填 `夹具资源库`。
   - 新建文件夹：`2月`、`10月`、`视频`、`待整理`，并在 `2月` 下建一个子文件夹（如 `2024`）。
   - 「导入…」→ 选「复制到资源库」：把图片放到对应文件夹、视频放 `视频/`、根目录图直接放到根目录；确保有一个近似副本视频覆盖查重时长分组。
   - 在左下「标签管理」新建分组与标签，通过详情区「+ 添加标签」分配标签；用星级设置不同评分。
   - 选中视频 → 播放/拖动进度条 → 「＋ 添加标记」两次（一次填备注，一次留空）。
   - 让浏览区加载出缩略图（可先点选各文件夹），并打开视频详情让元数据写入；如需后台时长索引，可切到「时长」排序等状态栏进度完成。
   - 在文件夹树中右键一个顶层文件夹选择「置顶」，确认文件夹面板排序为「手动排序」。
   - 如需“丢失文件”场景：关闭或切换后，从 `$stage\library` 中手工删除一个已入库的媒体文件（保留记录）。
   - 正常关闭应用（不要直接结束进程，以便 WAL 正常收尾、设置保存）。
5. 重启一次应用验证夹具可正常打开、数据齐全：
   ```powershell
   dotnet run --project src/FrameShelf.App -c Release -- --library "$stage\library"
   ```
6. 复制到仓库夹具目录（保留 `.frameshelf`，不要复制临时 `.tmp` 文件）：
   ```powershell
   $dest = "D:\project\FrameShelf\tests\fixtures\legacy-library"
   Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
   Copy-Item "$stage\library" $dest -Recurse
   # 检查没有遗留临时文件
   Get-ChildItem "$dest\.frameshelf" -Recurse -Force | Where-Object { $_.Name -like '*.tmp' }
   ```
7. 做一次文件级核对（不修改库）：
   ```powershell
   Get-Content "$dest\.frameshelf\library.json" -Raw
   Get-ChildItem "$dest\.frameshelf\thumbnails" | Select-Object Name, Length
   # 用字节检查缩略图是 JPEG（FF D8 FF）
   Format-Hex "$dest\.frameshelf\thumbnails\<id>.jpg" -Count 3
   # 可选：有 sqlite3 CLI 时只读查询（没有也不要紧）
   sqlite3 "file:$dest/.frameshelf/library.db?mode=ro" ".schema"
   sqlite3 "file:$dest/.frameshelf/library.db?mode=ro" "SELECT key, value FROM library_info; SELECT COUNT(*) FROM media; SELECT COUNT(*) FROM tag_groups; SELECT COUNT(*) FROM tags; SELECT COUNT(*) FROM media_tags; SELECT COUNT(*) FROM media_markers; SELECT * FROM folder_order;"
   ```

### 2.3 方式 B：在临时副本中用测试辅助代码生成（可选，自动化思路）

仓库里已有 `legacy/wpf/tests/FrameShelf.App.Tests/TestSupport.cs` 的 `TestLibrary.CreateAsync` / `TestRecords` 与各服务测试可参考。若希望可重复生成，**把 `legacy/wpf` 复制到临时目录**再在副本中加一个生成测试（不要改动仓库内 `legacy/wpf`），然后运行该测试把库写到目标目录：

```powershell
$copy = "$env:TEMP\frameshelf-legacy-copy"
robocopy D:\project\FrameShelf\legacy\wpf $copy /E /XD bin obj .vs
cd $copy
# 在 $copy\tests\FrameShelf.App.Tests 下新建 FixtureGenerationTests.cs（仅临时副本中存在）：
#   - LibraryService.CreateAsync(root, "夹具资源库")
#   - FolderScanner + ImportService.ImportAsync(ImportMode.Copy, ...) 复制小样本
#   - SqliteLibraryStore.CreateTagGroupAsync / CreateTagAsync / AddTagToMediaAsync / SetRatingAsync / AddMarkerAsync
#   - MetadataService.ExtractAsync + store.SaveMetadataAsync（或走 VideoDurationReader/索引器）
#   - ThumbnailService.GetThumbnailAsync 触发旧版真实缩略图生成
#   - SaveFolderOrderAsync(new FolderOrderState(FolderSortMode.Manual, [...]))
# 然后只运行该测试，把生成的库复制回 tests/fixtures/legacy-library/
dotnet test FrameShelf.sln -c Release --filter "FullyQualifiedName~FixtureGeneration"
```

注意：`ShellThumbnailGenerator` 依赖 WPF/COM，测试线程或主线程需是 STA（可参考 xUnit 下已有测试的写法，或在生成后改用方式 A 让界面加载一次缩略图）。千万不要把临时副本中的测试文件提交到仓库，也不要让生成过程依赖个人 `%LOCALAPPDATA%\FrameShelf\settings.json`（可用 `AppSettingsService` 的内部构造函数或直接写 `tests/fixtures/legacy-settings.json` 到临时路径，见 `AppSettingsServiceTests.cs`）。

### 2.4 生成后的双向验证（Phase 5 门禁）

1. **旧版读旧版**：用 `FrameShelf.exe --library <夹具副本>` 打开复制出的夹具确认可正常打开。
2. **新版读旧版**：Rust 集成测试读取 `tests/fixtures/legacy-library`（建议测试先复制到 `tempfile` 临时目录，避免修改夹具本体），断言 §1.1 每类数据与 `docs/DATA_COMPATIBILITY.md` 一致。
3. **旧版读新版**：Rust 侧在副本上写入/修改数据（新增媒体、标签、标记、评分、文件夹顺序、缩略图等）后，再用归档 WPF 版本打开同一副本，确认不报错且原有数据与新增字段可读；最后删除副本。
4. 新实现**不得**在测试中手写 `library.db`；需要“旧格式库”场景（例如没有 `tags.group_id` 的库）时，由旧版夹具或临时从夹具派生副本（仅删列/删表模拟）在测试代码中构造，并注明来源。

---

## 3. `legacy-settings.json` 字段说明

文件内容严格为旧版 `AppSettings` 的 camelCase JSON（无注释；UTF-8；2 空格缩进与旧版 `WriteIndented = true` 一致）。字段可空值、默认值与边界处理以 `legacy/wpf/src/FrameShelf.App/Models/AppSettings.cs` 与 `Services/AppSettingsService.cs` 为准，详见 `docs/DATA_COMPATIBILITY.md` §4。

| JSON 字段 | 本夹具的值 | 字段用途 | 读取后的期望结果（旧版行为，新实现必须一致） |
| --- | --- | --- | --- |
| `windowWidth` | `1320` | 主窗口宽度（DIP）；默认值 | 保持 `1320`（≥ 最小 800） |
| `windowHeight` | `840` | 主窗口高度（DIP）；默认值 | 保持 `840`（≥ 最小 500） |
| `windowLeft` | `120` | 主窗口左边位置（DIP，可空） | 保持 `120` |
| `windowTop` | `80` | 主窗口上边位置（DIP，可空） | 保持 `80` |
| `windowMaximized` | `false` | 上次是否最大化 | 保持 `false` |
| `leftColumnRatio` | `0.20061728395061729`（默认 `260/1296`） | 左栏占三栏总宽的比例 | **被旧像素字段覆盖**：见下方换算 |
| `rightColumnRatio` | `0.2932098765432099`（默认 `380/1296`） | 右栏占三栏总宽的比例 | **被旧像素字段覆盖**：见下方换算 |
| `leftColumnWidth` | `300` | **旧版遗留像素宽度**（仅用于迁移，保存时不再写出） | `300 / (1320 - 2×5) = 300/1310 ≈ 0.22900763358778625`，随后字段清空 |
| `rightColumnWidth` | `420` | **旧版遗留像素宽度**（仅用于迁移，保存时不再写出） | `420 / 1310 ≈ 0.32061068702290074`，随后字段清空 |
| `duplicatePreviewRatio` | `0.4` | 查重结果弹窗内“预览栏”占窗口宽度的比例（默认 `0.3134`，范围 0.15–0.75） | `0.4` |
| `duplicateToleranceMs` | `500` | 查重时长容差（毫秒），合法选项 `{0, 200, 500, 1000}`，默认 `1000` | 精确匹配 `500` |
| `leftTopRatio` | `0.6` | 左栏内“文件夹树”占左栏高度的比例（默认 0.6，范围 0.15–0.85） | `0.6` |
| `rightTopRatio` | `0.6` | 右栏内“预览”占右栏高度的比例（默认 0.6，范围 0.15–0.85） | `0.6` |
| `itemsPerRow` | `6` | 缩略图网格每行显示数量（范围 2–10，默认 5） | `6` |
| `ffmpegPath` | `"C:\\tools\\ffmpeg\\bin\\ffmpeg.exe"` | 缩略图兜底用 ffmpeg 可执行文件路径；`null` 或空表示用 `PATH` 中的 `ffmpeg`（该路径无需真实存在） | 保持该字符串（非空不校验存在性） |
| `playbackRate` | `1.5` | 视频预览倍速，合法档位 `{0.5, 0.75, 1, 1.25, 1.5, 2}`，默认 `1` | 精确匹配 `1.5` |
| `ratingNote` | `"周末重看清单：优先保留导演剪辑版"` | 全局唯一评分备注（启用时去首尾空白，最长 2000 字，留空清除） | 保持该字符串 |
| `thumbnailCacheLimitBytes` | `1073741824` | 每个资源库缩略图缓存上限（字节），默认 1 GiB；`0` = 不限，负数回退默认 | `1073741824` |
| `recentLibraries` | 2 项（见下） | 最近打开的资源库列表（最多 10 项；打开时按 `path` 插到最前，去重不区分大小写） | 2 项均保留，顺序不变（路径为示例占位路径，不要求存在） |
| `recentLibraries[].path` | `C:\FrameShelfFixtures\示例资源库`、`D:\Media\家庭影像库` | 资源库根目录绝对路径 | 原样保留；测试中不要依赖它们存在 |
| `recentLibraries[].name` | `示例资源库`、`家庭影像库` | 资源库显示名称 | 原样保留 |
| `recentLibraries[].lastOpened` | `2026-12-18T10:15:30+00:00`、`2026-12-10T08:05:00+00:00` | 最近打开时间（ISO 8601） | 原样解析为对应时间 |
| `dialogSizes` | 4 个键（见下） | 可调整大小弹窗的外部尺寸（DIP），键不可改名 | 4 项均保留（键不区分大小写） |
| `dialogSizes.duplicateVideos` | `{ "width": 1440, "height": 960 }` | 查重结果弹窗尺寸 | 1440×960 |
| `dialogSizes.importMedia` | `{ "width": 900, "height": 640 }` | 导入媒体弹窗尺寸 | 900×640 |
| `dialogSizes.moveTo` | `{ "width": 520, "height": 600 }` | “移动到…”弹窗尺寸 | 520×600 |
| `dialogSizes.tagPicker` | `{ "width": 560, "height": 640 }` | “添加标签”选择框尺寸 | 560×640 |

### 3.1 换算与断言要点

- 本文件故意同时包含旧字段 `leftColumnWidth`/`rightColumnWidth` 与新字段 `leftColumnRatio`/`rightColumnRatio`，用于验证**像素字段优先覆盖比例字段**的旧版行为；换算是用清洗后的 `windowWidth`（1320）减去 `2 × SplitterWidth(5)` 得到 `1310`，再 `Normalize`（`[0.02, 0.85]`、和上限 `0.90`）。
- 加载后断言（`docs/DATA_COMPATIBILITY.md` §4.3）：
  - `leftColumnRatio ≈ 300/1310 = 0.22900763358778625`（误差 < 1e-9）
  - `rightColumnRatio ≈ 420/1310 = 0.32061068702290074`
  - `leftColumnWidth == null`、`rightColumnWidth == null`
  - 中间栏比例 = `1 - left - right`，不落盘。
- 重新保存后断言：输出 JSON **不包含** `leftColumnWidth` / `rightColumnWidth` 两个键，但包含 `leftColumnRatio` / `rightColumnRatio` 及其它全部字段；其余字段往返后与上表期望一致。
- 该文件是**合法配置**测试样本；损坏文件（`settings.json.bad` 路径）、越界值、未知字段、非法 dialogSizes 等负向用例由 Rust 单元测试用内联 JSON 构造（参考旧测试 `legacy/wpf/tests/FrameShelf.App.Tests/AppSettingsServiceTests.cs`），不必再往本目录堆多个小文件。
