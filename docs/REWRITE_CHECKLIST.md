# FrameShelf Rust 重写验收清单

> 用途：把 `legacy/wpf/README.md` 功能清单、`docs/ARCHITECTURE.md` 关键流程与交互边界、`docs/ROADMAP.md` 条目转成可勾选、可验证的验收项，按 `docs/RUST_REWRITE_PLAN.md` 的 Phase 1–5 分组。
>
> 图例与约定：
> - **来源**：`README「…」` 指 `legacy/wpf/README.md` 的功能条目；`ARCH §…` 指 `docs/ARCHITECTURE.md` 章节；`ROADMAP …` 指 `docs/ROADMAP.md` 条目；`PLAN …` 指 `docs/RUST_REWRITE_PLAN.md`。
> - **验证**：`Rust 单元测试` / `集成测试`（tempfile + 实际 SQLite/文件系统）/ `Rune headless 测试` / `人工回归`；可组合。
> - **旧实现**：路径相对 `legacy/wpf/src/FrameShelf.App/`；`Tests/` 指 `legacy/wpf/tests/FrameShelf.App.Tests/` 下的测试文件。用于定位实现与回归参照，不代表要照搬 C# 结构。
> - 每条检查项前的编号（`P1-xx`、`P2-xx`…、`H-xx`）可用于测试名/提交说明/回归记录引用。
> - 数据字段级契约见 `docs/DATA_COMPATIBILITY.md`；夹具生成见 `tests/fixtures/README.md`。

## 0. 范围与门禁说明

### 0.1 验收总门禁（对应 PLAN §1.3）

1. **数据兼容（单向、最简单兼容）**：尝试读取旧版本创建的资源库；读取成功则使用，读取失败则提示用户并丢弃旧数据，按新版格式创建新数据；不要求旧版本能打开新版本创建或修改后的资源库 → 见 P5-04、P5-06。
2. **配置兼容**：直接读取旧版 `settings.json`，字段语义与默认值一致 → 见 P1-36～P1-42、P5-05。
3. **功能对等**：`legacy/wpf/README.md` 功能清单逐项回归通过；原 546 个测试中可迁移部分全部迁移并通过；关键界面交互用 Rune headless 测试 + 人工清单双重验证 → 见 Phase 1–4 及 P5-01、P5-09、P5-10。
4. **性能不回退**：打开大资源库、滚动缩略图、切筛选/排序、查重扫描期间界面不卡顿；机械硬盘 IO 串行化原则保持 → 见 P4-18～P4-20、P5-12。
5. **许可证合规**：GPLv2+ 全文、第三方声明、mpv/FFmpeg 对应源码获取方式与构建说明、关于页署名 → 见 P5-17。
6. **可发布**：源码一键构建便携目录 `dist/FrameShelf/`，干净 Windows 10 2004+/11 x64 直接运行，无 WebView2 等额外运行时依赖；更新=拉取源码/标签后重建并保留用户数据 → 见 P5-13～P5-16。

### 0.2 不在本次（Windows 等价）重写范围（**不要列为验收项**）

以下功能在 `README「当前状态」/功能清单末尾`、`ROADMAP` 中为未实现/未勾选，或 `PLAN §1.2/§2.5` 明确排除。架构上留扩展点即可，**不纳入本次验收、也不要求在本期实现**：

- **设置页**（含 ffmpeg 路径/导入默认值/缓存上限等设置界面、缩略图缓存手动清理入口）：`legacy/wpf/README.md:7,41`、`ROADMAP Phase 6`、`ROADMAP Phase 2` 未勾选条目；注意：**`thumbnailCacheLimitBytes` 仍须兼容读取；旧版 `ffmpegPath` 在 Rust 实现中仅作为未知字段忽略、保存时不再写出**（属于 P1-37，不是设置页）。
- **文件夹变化监视 / 自动刷新**（`FileSystemWatcher`）：`legacy/wpf/README.md:41`、`ROADMAP Phase 6`、`ARCH §9`。
- **大资源库分页加载**：`legacy/wpf/README.md:40`、`ROADMAP Phase 6`、`ARCH §9`；本期浏览区一次性载入当前查询结果、UI 层按行虚拟化（ARCH §7）。
- **日志与崩溃报告**：`legacy/wpf/README.md:41`、`ROADMAP Phase 6`；`AppSettings` 源码中没有日志字段/路径，不要凭 ARCH §3.2 的叙述新增验收项。
- **多帧抽帧哈希**（ffmpeg 取片头、片尾与中间帧）与**两路并排对比**：`ROADMAP Phase 5.1` 未勾选。
- **WPF 路线图中的界面自动化测试全覆盖、图标/安装包/发布配置（安装器、MSIX）**：`ROADMAP Phase 6`；Rust 计划有自己的 headless 测试与便携目录发布要求（Phase 3/5），WPF 的安装器与“自动化测试全覆盖”不纳入；`PLAN §1.2` 明确“界面自动化测试全覆盖”不纳入验收（关键界面 headless 回归仍要做，见 P3-53、P5-09）。
- **贡献指南**：`ROADMAP Phase 6` 未勾选。
- **评分与标签跨资源库导入导出**、**“显示资源库数据文件”开关**、**把“复制导入保留来源目录结构/冲突自动重命名”做成可选项**、**创建库时是否改在其下新建子文件夹**、**缩略图随应用分发方式**：`ARCH §9` 列为未实现或待确认的设计点，非验收项。
- **Android 版本与局域网访问另一设备资源（Phase 6）**：本期只做架构预留（trait 边界、模型可序列化、响应式布局意识，见 P5-20），不写网络代码、不引入服务端依赖，不作为 Windows 等价验收项（`PLAN §1.2/§2.5`）。
- **`rune-media-av::Player` 作为主播放器**：`PLAN §2.4` 已明确不采用（格式覆盖与非 1× 音频时间伸缩不满足），播放后端采用 libmpv。

---

## Phase 1 — 核心模型、规则与存储

对应旧代码：`Models/`、`Models/*Rules.cs`、`ViewModels/*Rules.cs`、`Services/SqliteLibraryStore.cs`、`Services/LibraryService.cs`、`Services/AppSettingsService.cs`、`Services/FolderScanner.cs`。

### 1.1 模型与纯规则

- [ ] P1-01 **媒体基础模型**：`MediaRecord`（id/locationKind/path/folder/fileName/kind/sizeBytes/lastWriteTime/importedAt/rating）与 `MediaKind`（Image=0、Video=1）、`MediaLocationKind`（Library=0、Referenced=1）语义一致 — 来源：ARCH §6、README「导入媒体」；验证：Rust 单元测试；旧实现：`Models/MediaRecord.cs`、`MediaKind.cs`、`MediaLocationKind.cs`、`MediaItem.cs`
- [ ] P1-02 **扩展名白名单**：图片 `jpg/jpeg/jfif/png/gif/bmp/webp/tif/tiff/avif/heic/heif`；视频 `mp4/m4v/mkv/avi/mov/wmv/flv/webm/mpg/mpeg/ts/m2ts/3gp/ogv`；可动图 `gif/webp/png/avif`；匹配不区分大小写 — 来源：ARCH §5.1、README「缩略图网格/预览」；验证：Rust 单元测试；旧实现：`Models/MediaFormats.cs:10-45`（参照 `Tests/MediaFormatsTests.cs`）
- [ ] P1-03 **批量重命名命名规则**（`BatchRenameRules`）：单个文件直接改成输入名称；多选按当前显示顺序命名为「名称 (1)」「名称 (2)」…（不补零）；输入以「(数字)」结尾时从该数字开始；每个文件各自保留扩展名；已占用名称顺延跳过；前面文件腾出的名称可让给后面且不覆盖尚未改名的文件 — 来源：README「重命名」、ARCH §3.5、ROADMAP Phase 1；验证：Rust 单元测试；旧实现：`Models/BatchRenameRules.cs`、`Models/BatchRenameResult.cs`（参照 `Tests/BatchRenameRulesTests.cs`）
- [ ] P1-04 **名称校验规则**：空名称、非法字符 `\ / : * ? " < > |`、Windows 保留名称（如 `CON`）、过长（按各文件扩展名分别计算）、末尾句点/空格、`.`/`..` 拒绝；文件夹重命名不得包含路径分隔符、不自动改名、支持仅改大小写 — 来源：ARCH §3.5、README「重命名/文件夹整理」；验证：Rust 单元测试；旧实现：`Models/BatchRenameRules.cs`、`Services/LibraryOrganizer.cs:781-809+`（参照 `Tests/BatchRenameRulesTests.cs`、`Tests/LibraryOrganizerTests.cs`）
- [ ] P1-05 **文件夹树规则**（`FolderTreeRules`）：外层与子层自然排序；仅顶层支持手动顺序；未记录文件夹排在已记录之后并按名称排序；显示时忽略记录中已不存在的文件夹；`PinFirst` 语义（置顶后其余保持相对顺序）；名称排序时保留手动顺序记录 — 来源：README「文件夹整理」「顶层文件夹手动排序」、ARCH §3.5；验证：Rust 单元测试；旧实现：`ViewModels/FolderTreeRules.cs`、`Helpers/NaturalStringComparer.cs`、`Models/FolderOrderState.cs`（参照 `Tests/FolderTreeViewModelTests.cs`）
- [ ] P1-06 **查重时长容差选项**：`{0, 200, 500, 1000}` 毫秒（标签「严格相同 / ±0.2 秒 / ±0.5 秒 / ±1 秒」，默认 1000）；`ResolveTolerance` 精确匹配优先，否则取 ≤ 给定值的最大选项（小于最小值落到 0） — 来源：README「按时长查重」、ARCH §4.7；验证：Rust 单元测试；旧实现：`ViewModels/DuplicateScanRules.cs:18-50`、`Models/DuplicateScanModels.cs:21-38`（参照 `Tests/DuplicateScanRulesTests.cs`、`Tests/AppSettingsServiceTests.cs:230-247`）
- [ ] P1-07 **时长锚点聚类**（`GroupByDuration`）：以组内最短成员为锚，只有与锚相差 ≤ 容差的才并入（禁止链式合并）；容差 0 = 毫秒完全相同；组至少 2 人；按锚点时长升序、成员按时长（再文件名不区分大小写、id）排序；无时长候选不进入分组 — 来源：ARCH §5.7、README「按时长查重」；验证：Rust 单元测试；旧实现：`ViewModels/DuplicateScanRules.cs:52+`
- [ ] P1-08 **画面指纹与相似度**（`ThumbnailFingerprint` / `SplitByPicture`）：9×8 灰度 dHash 64 位指纹；汉明距离 ≤ 10 位（约 84% 一致）视为同一画面并换算百分比；每组以第一条有指纹成员为锚避免链式合并 — 来源：ARCH §5.7、README「查重的画面比对」；验证：Rust 单元测试；旧实现：`Services/ThumbnailFingerprint.cs`、`ViewModels/DuplicateScanRules.cs`（参照 `Tests/ThumbnailFingerprintTests.cs`、`Tests/DuplicateScanRulesTests.cs`）
- [ ] P1-09 **查重画面再分组与建议保留**：时长组内按画面拆分；画面与所有成员不同或无指纹者各自单独成组并标「无重复」（`SinglePicture`）；全组无指纹时不拆分；建议保留 = 文件最大，大小相同则库内优先、再最早导入；单独成组默认不勾选且不参与「每组只留一个」 — 来源：ARCH §5.7、README「查重的画面比对」；验证：Rust 单元测试；旧实现：`ViewModels/DuplicateScanRules.cs`、`Models/DuplicateScanModels.cs`
- [ ] P1-10 **标签分组规则**（`TagGroupRules`）：一个标签最多属于一个分组；分组只用于归类不影响筛选/媒体标签；分组按名称自然排序、组内标签按名称排序；找不到分组的标签归入「未分组」；删除分组仅把其中标签置为未分组 — 来源：README「标签分组」、ARCH §4.4/§5.5；验证：Rust 单元测试；旧实现：`ViewModels/TagGroupRules.cs`、`Models/Tag.cs`、`Models/TagGroup.cs`（参照 `Tests/TagGroupRulesTests.cs`）
- [ ] P1-11 **定位到文件夹规则**（`RevealRules`）：库内文件用相对路径、外部引用用绝对路径判断所在节点；资源库根目录下文件无自己的节点，只显示「资源库根目录」且不可点击 — 来源：README「定位到文件夹」、ARCH §4.8；验证：Rust 单元测试；旧实现：`ViewModels/RevealRules.cs`（参照 `Tests/RevealRulesTests.cs`）
- [ ] P1-12 **窗口/弹窗尺寸规则**（`WindowSizeRules`）：保存尺寸无效（非有限、≤0）时返回 false；否则夹到 `[min(max(窗口最小值, 兜底 200×150)), 工作区上限（不小于最小值）]` — 来源：ARCH §3.5、PLAN §2.4；验证：Rust 单元测试；旧实现：`Helpers/WindowSizeRules.cs`（参照 `Tests/WindowSizeRulesTests.cs`）
- [ ] P1-13 **元数据索引导航规则**（`MetadataIndexRules`）：批次 24、id 游标、只读当前选中库内文件夹的视频、汇总节点不索引、播放占用延后等纯判定 — 来源：ARCH §5.3、PLAN Phase 1；验证：Rust 单元测试；旧实现：`ViewModels/MetadataIndexRules.cs`（参照 `Tests/MetadataIndexRulesTests.cs`）
- [ ] P1-14 **拖放过滤规则**（`BrowseDropRules`）：只接受存在的文件夹与扩展名受支持的文件；去重（不区分大小写/路径重复）；不支持项拒绝 — 来源：ARCH §3.4、PLAN Phase 1；验证：Rust 单元测试；旧实现：`ViewModels/BrowseDropRules.cs`（参照 `Tests/BrowseDropTests.cs`）
- [ ] P1-15 **评分备注规则**（`RatingNoteRules`）：去首尾空白，最长 2000 字符，超长截断，空字符串表示无备注 — 来源：README「评分备注」、ARCH §5.5；验证：Rust 单元测试；旧实现：`Models/RatingNoteRules.cs`（参照 `Tests/RatingNoteRulesTests.cs`）
- [ ] P1-16 **浏览缩放规则**（`BrowseZoom`）：每行 2–10 个，默认 5；`Clamp` — 来源：README「资源浏览缩放」、ARCH §4.2；验证：Rust 单元测试；旧实现：`Models/BrowseZoom.cs`（参照 `Tests/BrowseZoomTests.cs`）
- [ ] P1-17 **三栏比例规则**（`ColumnRatios`）：默认左 `260/1296`、右 `380/1296`；单侧有限正数夹到 `[0.02, 0.85]`，无效/非正回退默认；左右和超 `1-0.10` 时等比缩到 0.90；中间栏 = `1 - 左 - 右` — 来源：ARCH §4.1；验证：Rust 单元测试；旧实现：`Models/ColumnRatios.cs`（参照 `Tests/ColumnRatiosTests.cs`）
- [ ] P1-18 **播放倍速规则**（`PlaybackRates`）：档位 `{0.5, 0.75, 1, 1.25, 1.5, 2}`，默认 `1.0`；`Normalize` 取最接近档（等距取靠前档）；NaN/∞/≤0 回 `1.0`；显示格式 `0.##×`（始终点小数分隔符） — 来源：README「视频倍速播放」、ARCH §5.4；验证：Rust 单元测试；旧实现：`Models/PlaybackRates.cs`（参照 `Tests/PlaybackRateTests.cs`）
- [ ] P1-19 **标记与元数据模型约束**：`MediaMarker` 备注去首尾空白、≤200 字符；`MediaMetadata` 字段（宽/高/时长/视频编码/音频编码/码率/帧率/extractedAt）；标签/分组名去首尾空白、非空、≤50 字符；核心模型可 `serde` 序列化（为 Phase 6 预留） — 来源：ARCH §4.5/§5.3/§5.5、PLAN §2.5；验证：Rust 单元测试；旧实现：`Models/MediaMarker.cs`、`MediaMetadata.cs`、`SqliteLibraryStore.cs:1762-1794`

### 1.2 SQLite 存储与查询（`SqliteLibraryStore` 对标实现）

- [ ] P1-20 **schema 完全一致**：8 张业务表（`library_info`、`media`、`media_metadata`、`tag_groups`、`tags`、`media_tags`、`media_markers`、`folder_order`）与 5 个索引的列/类型/NOT NULL/默认值/主键/外键/CHECK/UNIQUE/COLLATE 与 `docs/DATA_COMPATIBILITY.md` §3 一致；WAL；每连接 `PRAGMA foreign_keys = ON` — 来源：ARCH §6、README「数据存储」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:29-88,140-194,1625-1652`（参照 `Tests/SqliteLibraryStoreTests.cs`）
- [ ] P1-21 **数据库访问串行化**：所有存储操作经单一工作线程/通道串行执行；不在 UI 线程做 SQL/磁盘；每次操作独立连接（或等价串行封装），不依赖连接池 — 来源：ARCH §7、PLAN §2.4；验证：集成测试 + 代码审查；旧实现：`Services/SqliteLibraryStore.cs`、`Services/BackgroundWork.cs`（参照 `Tests/BackgroundWorkTests.cs`）
- [ ] P1-22 **初始化、版本号与迁移路径**：建表/建索引全部 `IF NOT EXISTS`；`tags.group_id` 缺列时 `PRAGMA table_info(tags)` 后 `ALTER TABLE … ADD COLUMN … ON DELETE SET NULL`；`schema_version` 缺失写 `1`，解析失败/`>1`/`<1` 分别报对应错误；不提升版本；未知 `library_info` 键/未知表保留 — 来源：ARCH §6、README「数据存储」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:140-234`（参照 `Tests/SqliteLibraryStoreTests.cs:757-797`）
- [ ] P1-23 **媒体批量插入**：事务、显式列、`ON CONFLICT(location_kind, path) DO NOTHING`、返回实际插入行与新 id、`imported_at` 缺省 UtcNow、参数上限分块（900） — 来源：ARCH §3.4/§6；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:14,442-530`
- [ ] P1-24 **媒体查询与筛选**：按 `location_kind` + 精确 `folder` / 含子文件夹（根目录 `""` 表示全部子孙）；`UnratedOnly`；`MinRating`；标签筛选 All（`HAVING COUNT(DISTINCT tag_id) = N`）/ Any；`file_name LIKE` 不区分大小写并转义 `\ % _`；不同维度 AND 组合 — 来源：ARCH §4.3/§5.1；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:242-287,1654-1741`、`Models/MediaQuery.cs`（参照 `Tests/BrowseFolderFilterTests.cs`、`Tests/BrowseSortTests.cs`）
- [ ] P1-25 **排序**：文件名/大小/时长（`CASE WHEN kind = 0 THEN 0 ELSE COALESCE(duration_ms, 0) END`）/修改时间/评分/导入时间；次排序 `file_name ASC, id ASC`；随机先 `id ASC` 取回再以 `Random(seed)` 做 Fisher–Yates，同种子同序且忽略升降序 — 来源：README「按文件夹、评分、标签、文件名筛选与排序」「随机排序」、ARCH §4.3；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:90-102,254-299`
- [ ] P1-26 **计数与文件夹统计**：`CountMediaAsync` 复用同一筛选；`GetFoldersAsync` 按 `(location_kind, folder)` 分组计数 — 来源：ARCH §6、README「文件夹整理」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:423-439,724-753`
- [ ] P1-27 **查重时长查询** `QueryVideoDurationsAsync`：`LEFT JOIN media_metadata`，`kind = 1` + 文件夹范围，取 `duration_ms`（缺失 0）、宽、高，按 `COALESCE(duration_ms,0) ASC, file_name COLLATE NOCASE ASC` — 来源：ARCH §5.7 第 2 步；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:349-420`（参照 `Tests/SqliteLibraryStoreDurationQueryTests.cs`）
- [ ] P1-28 **待索引视频查询**：`QueryVideosWithoutMetadataAsync`（`media_metadata.media_id IS NULL AND media.id > @afterId ORDER BY id LIMIT`）与 `CountVideosWithoutMetadataAsync`，同上文件夹范围 — 来源：ARCH §5.3；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:301-347,350-390`
- [ ] P1-29 **媒体状态更新与整理写库**：`UpdateFileStateAsync`（大小/修改时间）；`MoveMediaAsync`（path+folder）；`RenameMediaAsync`（path+file_name）；`RenameFolderAsync`（仅 `location_kind = 0` 的 path/folder 前缀替换，`LIKE @folderPrefix ESCAPE '\'`） — 来源：ARCH §3.5、README「文件夹整理/重命名」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:609-721`
- [ ] P1-30 **移出与文件夹内删除**：`RemoveMediaAsync` 按 id 分块删除；`RemoveMediaInFolderAsync` 仅删 `location_kind=0` 且 `folder = @folder OR folder LIKE @folderPrefix`，`RETURNING id`；外键开启时级联删除元数据/标签关联/标记 — 来源：ARCH §3.6/§6；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:532-607`
- [ ] P1-31 **评分批量设置**：只接受 0–5（否则报错），事务分块更新 — 来源：ARCH §5.5；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:860-908`
- [ ] P1-32 **标签/标签分组 CRUD 与关联**：名称 trim/非空/≤50；不区分大小写重名（先查再插，并捕获约束冲突转友好错误）；分组不存在时拒绝挂接；`AddTagToMediaAsync` 用 `INSERT OR IGNORE … SELECT … WHERE id IN`；移除关联仅匹配 tag+media；删除分组在事务内先置空 `tags.group_id` 再删分组；读取标签带媒体计数并按名称排序；`GetAllMediaTagsAsync` 按标签名、id 排序 — 来源：ARCH §4.4/§5.5、README「标签分组」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:910-1392,1762-1794`
- [ ] P1-33 **元数据读写**：`GetMetadataAsync` 空行返回对象（可空列为 null）；`SaveMetadataAsync` 为 upsert（冲突按 `media_id` 更新全部列）；`duration_ms` 按 `(long)TotalMilliseconds` 写入；`extracted_at` 缺省 UtcNow — 来源：ARCH §5.3/§6；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:1394-1483`（参照 `Tests/SqliteLibraryStoreTests.cs:799-844`）
- [ ] P1-34 **进度标记 CRUD**：`position_ms < 0` 拒绝；备注写入/更新前规范化（trim、≤200）；读取按 `position_ms, id`；更新备注只改 note；按 id 删除；随媒体级联删除 — 来源：ARCH §4.5/§6、README「视频进度标记」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:1485-1611`（参照 `Tests/MediaMarkerStoreTests.cs`）
- [ ] P1-35 **文件夹排序状态读写**：`GetFolderOrderAsync` 读 `library_info.folder_sort_mode`（仅 `manual` 视为手动，其它为名称）+ `folder_order ORDER BY position, folder`；`SaveFolderOrderAsync` 事务内清空重写并去重（不区分大小写）并 upsert 模式键（`manual`/`name`） — 来源：ARCH §3.5/§6、README「顶层文件夹手动排序」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:755-858`

### 1.3 设置服务

- [ ] P1-36 **settings.json 读写基础**：路径 `%LOCALAPPDATA%\FrameShelf\settings.json`；camelCase + 2 空格缩进；文件缺失用默认值；反序列化异常或 null → 原文件改名 `settings.json.bad`（覆盖）并用默认值；保存经同目录 `.<name>.<guid>.tmp` 原子替换并清理临时文件 — 来源：README「数据存储」、ARCH §3.2、PLAN §2.4；验证：Rust 单元测试 + 集成测试；旧实现：`Services/AppSettingsService.cs:24-28,50-99,136-159,323-336`（参照 `Tests/AppSettingsServiceTests.cs`）
- [ ] P1-37 **全部 20 个字段、默认值与边界处理**：与 `docs/DATA_COMPATIBILITY.md` §4.2 逐行一致（windowWidth 1320/min 800、windowHeight 840/min 500、windowLeft/Top 可空非有限→null、windowMaximized、leftColumnRatio 260/1296、rightColumnRatio 380/1296 及 Normalize、leftColumnWidth/rightColumnWidth、duplicatePreviewRatio 0.3134 夹 0.15–0.75、duplicateToleranceMs 1000 吸附选项、leftTopRatio/rightTopRatio 0.6 夹 0.15–0.85、itemsPerRow 5 夹 2–10、ffmpegPath 旧版字段读取时忽略且保存时不再写出、playbackRate 1.0 吸附档位、ratingNote 空串 trim ≤2000、thumbnailCacheLimitBytes 1073741824 负数→默认 0=不限、recentLibraries、dialogSizes） — 来源：README「数据存储/弹窗尺寸记忆/视频倍速播放/评分备注」、ARCH §3.5/§4.1/§5.5；验证：Rust 单元测试；旧实现：`Models/AppSettings.cs`、`Models/ColumnRatios.cs`、`Models/BrowseZoom.cs`、`Models/PlaybackRates.cs`、`Models/RatingNoteRules.cs`、`Services/AppSettingsService.cs:161-225`
- [ ] P1-38 **旧像素字段换算**：`shared = max(1, 清洗后 windowWidth - 2×5)`；`leftColumnWidth`/`rightColumnWidth` 存在时覆盖对应 ratio；随后清空且保存时不再写出这两个字段；换算后仍执行 `ColumnRatios.Normalize` — 来源：README「数据存储」、ARCH §4.1、PLAN §2.4；验证：Rust 单元测试；旧实现：`Services/AppSettingsService.cs:266-287`、`Models/AppSettings.cs:38-47`（参照 `Tests/AppSettingsServiceTests.cs:183-212`）
- [ ] P1-39 **最近资源库列表**：按 `path` 不区分大小写去重插到最前、`LastOpened = UtcNow`、最多 10 项；移除按 path 不区分大小写；读取时跳过 null/空白 path 项、`name` 为 null 写 `""`、最多取前 10 项 — 来源：README「启动时自动打开最近访问的资源库」、ARCH §3.3；验证：Rust 单元测试；旧实现：`Services/AppSettingsService.cs:16,102-134,199-223`（参照 `Tests/AppSettingsServiceTests.cs:345-393`）
- [ ] P1-40 **dialogSizes 键与清理**：4 个固定键 `duplicateVideos` / `importMedia` / `moveTo` / `tagPicker`；键去空白后非空；宽高必须有限、>0、≤100000；键不区分大小写；JSON 键大小写保持 — 来源：README「弹窗尺寸记忆」、ARCH §3.5；验证：Rust 单元测试；旧实现：`Helpers/DialogSizeMemory.cs:11-20`、`Services/AppSettingsService.cs:18-19,231-264`（参照 `Tests/AppSettingsServiceTests.cs:299-343`）
- [ ] P1-41 **旧版 settings.json 夹具读取断言**：读取 `tests/fixtures/legacy-settings.json` 后各字段值与 §3.1 期望一致（`leftColumnRatio ≈ 300/1310`、`rightColumnRatio ≈ 420/1310`，旧字段清空）；再保存后 JSON 不含旧字段且包含全部新字段 — 来源：PLAN §1.3 门禁 2、§6；验证：集成测试；旧实现：`Services/AppSettingsService.cs`；夹具：`tests/fixtures/legacy-settings.json`
- [ ] P1-42 **配置存于用户目录而非资源库/便携目录**：应用级配置不写入资源库 `.frameshelf`，不随 `dist/FrameShelf/` 打包位置变化 — 来源：ARCH §3.2、PLAN §1.3/§2.1；验证：集成测试；旧实现：`Services/AppSettingsService.cs:136-140`

### 1.4 资源库生命周期与扫描

- [ ] P1-43 **创建资源库**：已是资源库则拒绝；对根路径 `GetFullPath` 去尾分隔符；名称 trim 后为空回退根文件夹名/完整路径；建根目录与 `.frameshelf`（尽力设隐藏）；写 `library.json`（formatVersion=1、name、createdAt=UtcNow）；初始化 `library.db`（建表、schema_version）；已有媒体不自动入库 — 来源：README「资源库」、ARCH §3.3、ROADMAP Phase 1；验证：集成测试；旧实现：`Services/LibraryService.cs:42-90`、`Models/Library.cs`、`Models/LibraryManifest.cs`（参照 `Tests/LibraryServiceTests.cs`）
- [ ] P1-44 **打开资源库与校验**：无 `.frameshelf/library.json` 判为非资源库并报“该文件夹不是资源库”；manifest JSON 异常/null 报“资源库标识文件已损坏”；`formatVersion > 1` 与 `< 1` 分别报对应错误（只接受 1）；name 空白回退根文件夹名；初始化存储并执行迁移 — 来源：ARCH §3.3、PLAN §1.3 门禁 1；验证：集成测试；旧实现：`Services/LibraryService.cs:19-39,93-144`
- [ ] P1-45 **`--library` 启动参数解析**：支持 `--library <path>` 与 `--library=<path>`（不区分大小写）；无该参数时打开最近资源库；两者都没有进入空状态；打开失败不抛异常而通过状态栏/提示报告 — 来源：README「快速开始」、ARCH §3.3、PLAN Phase 3；验证：Rust 单元测试 + Rune headless 测试；旧实现：`ViewModels/MainViewModel.cs:189-218,1752-1760`
- [ ] P1-46 **文件夹扫描器**（`FolderScanner`）：按白名单枚举文件/文件夹（递归与非递归），跳过 `.frameshelf`，为导入提供候选（含大小、修改时间、kind） — 来源：ARCH §3.4/§5.1；验证：集成测试；旧实现：`Services/FolderScanner.cs`、`Models/ImportModels.cs`、`Models/MediaItem.cs`
- [ ] P1-47 **Phase 1 测试迁移与夹具兼容**：迁移原规则/存储/设置/资源库测试（预计 ~180–220 个）；新增旧库夹具（`tests/fixtures/legacy-library` 生成后）完整读取且字段一致的测试；旧版→新版读取兼容测试骨架就绪 — 来源：PLAN Phase 1；验证：Rust 单元测试 + 集成测试；旧实现：`Tests/` 中 `*RulesTests.cs`、`SqliteLibraryStoreTests.cs`、`SqliteLibraryStoreDurationQueryTests.cs`、`AppSettingsServiceTests.cs`、`LibraryServiceTests.cs`、`MediaMarkerStoreTests.cs`、`MediaFormatsTests.cs`、`ColumnRatiosTests.cs`、`BrowseZoomTests.cs`、`PlaybackRateTests.cs`、`RatingNoteRulesTests.cs`、`RevealRulesTests.cs`、`TagGroupRulesTests.cs`、`WindowSizeRulesTests.cs`、`MetadataIndexRulesTests.cs`、`ThumbnailFingerprintTests.cs`

---

## Phase 2 — 业务服务移植

对应旧代码：`ImportService`、`LibraryOrganizer`、`ThumbnailService/Cache/Loader`、`ShellThumbnailGenerator`、`FfmpegThumbnailGenerator`、`SkiaImageThumbnailGenerator`、`MediaInfoMetadataService`、`MetadataIndexer`、`VideoDurationReader`、`DuplicateScanService`、`MediaPlaybackCoordinator`。

### 2.1 导入（`ImportService`）

- [ ] P2-01 **三种导入方式语义**：复制到资源库（复制文件、记录相对路径）；剪切到资源库（移动文件、原位置移除、开始前二次确认）；仅引用（留在原位置、记录绝对路径）；用户选定方式后界面任何位置不自行改变方式 — 来源：README「导入媒体」、ARCH §3.4；验证：集成测试 + Rune headless 测试；旧实现：`Services/ImportService.cs`、`Models/ImportModels.cs`、`ViewModels/ImportDialogViewModel.cs`（参照 `Tests/ImportServiceTests.cs`、`Tests/ImportDialogViewModelTests.cs`）
- [ ] P2-02 **导入目标路径规则**：导入文件夹 = 在目标文件夹下重建「源文件夹名 + 相对子路径」；导入单个文件 = 放资源库根目录或选中的库内文件夹；来源已在资源库文件夹内 = 不传输，直接登记为库内文件；`TargetFolder` 规范化为相对路径且剔除 `.`/`..` — 来源：ARCH §3.4、README「拖放导入」；验证：集成测试；旧实现：`Services/ImportService.cs:260-380`
- [ ] P2-03 **重复与冲突规则**：同一路径已入库则跳过；复制/剪切时目标已存在且大小与修改时间（截断到秒）相同 = 不传输直接登记目标（剪切原文件留在原位并纳入结果说明）；否则自动选择空闲名称（`名称 (2)` 等）入库；同批计划内也不重名 — 来源：ARCH §3.4；验证：集成测试；旧实现：`Services/ImportService.cs:260-410`
- [ ] P2-04 **导入进度、取消与结果**：报告已处理/总数、已复制字节/总字节、当前文件；取消时把已处理批次入库后抛出；结果含 Imported/Skipped/Failed/Errors；可恢复的文件错误（IO/权限等）不中止整批 — 来源：ARCH §3.4/§4.6/§7；验证：集成测试；旧实现：`Services/ImportService.cs:60-179`、`Models/ImportModels.cs`（参照 `Tests/ImportServiceTests.cs`）
- [ ] P2-05 **剪切后清理空目录**：仅当所有移动完成且来源目录已变空时删除空来源目录；仍含其它文件的目录保留 — 来源：ARCH §3.4；验证：集成测试；旧实现：`Services/ImportService.cs:166-170` 及 `RemoveEmptySourceDirectories`
- [ ] P2-06 **批量入库事务**：候选按 `BatchSize` 分批、每批经存储批量插入（事务）；跳过/冲突由存储返回值统计 — 来源：ARCH §3.4/§7；验证：集成测试；旧实现：`Services/ImportService.cs:108-129`、`FlushAsync`
- [ ] P2-07 **导入结果与后续刷新**：导入完成（且用户确实导入成功）后刷新文件夹树、标签与浏览区，并重新确定时长索引范围；进度/结果文案动词与实际方式一致（复制/剪切/登记引用）；剪切结果仅在确实移走所有文件时说明原文件已移走 — 来源：README「导入媒体/拖放导入」、ARCH §3.4；验证：集成测试 + Rune headless 测试；旧实现：`ViewModels/ImportDialogViewModel.cs`、`ViewModels/MainViewModel.cs`

### 2.2 整理（`LibraryOrganizer` / 文件夹与重命名）

- [ ] P2-08 **文件夹枚举**：列出资源库内全部目录（含空目录），跳过 `.frameshelf`；列出 reparse point 但不深入遍历；返回相对路径并按不区分大小写排序；在后台执行 — 来源：ARCH §3.5/§7、README「文件夹整理」；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs:60-105`
- [ ] P2-09 **新建文件夹**：在选中库内文件夹或根目录下创建；名称校验；目标已存在（文件或文件夹）拒绝；目标必须在资源库内；失败给出可读错误 — 来源：README「文件夹整理」、ARCH §3.5；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs:108-146`（参照 `Tests/LibraryOrganizerTests.cs`）
- [ ] P2-10 **重命名文件夹**：只改文件夹名（不允许路径分隔符）；目标已存在提示“已存在”不自动改名；支持只改大小写；磁盘目录改名后把该文件夹及子文件夹中库内媒体的 `path`/`folder` 前缀整体替换；记录更新失败把目录改回原名；根目录/外部引用/数据目录不允许 — 来源：README「重命名」、ARCH §3.5；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs:149-260`、`Services/SqliteLibraryStore.cs:695-721`（参照 `Tests/LibraryOrganizerTests.cs`）
- [ ] P2-11 **删除文件夹**：选中库内文件夹连同所有子项移入回收站并删除记录与缩略图；先删磁盘再删记录；磁盘删除失败（占用等）不改记录；磁盘已不存在则跳过磁盘操作直接删记录与缩略图不报错；返回受影响媒体数以便提示；根目录/外部引用/数据目录不允许 — 来源：README「文件夹整理」、ARCH §3.5/§3.6；验证：集成测试 + 人工回归；旧实现：`Services/LibraryOrganizer.cs:629-668,762-779`
- [ ] P2-12 **移动媒体（移动到…）**：把选中库内文件移动到目标文件夹并更新记录；目标已有同名自动重命名；数据库更新失败把文件移回原处；外部引用不参与；返回每个文件的移动结果（含改名/失败信息/汇总） — 来源：README「文件夹整理」、ARCH §3.5；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs`（MoveMediaAsync）、`Services/SqliteLibraryStore.cs:645-660`、`Models/MoveResult.cs`（参照 `Tests/LibraryOrganizerTests.cs`、`Tests/MoveToDialogViewModelTests.cs`）
- [ ] P2-13 **单个重命名**：保持扩展名不变；已有同名提示“已存在”不自动改名；空/非法/保留名/过长拒绝；外部引用直接拒绝不能修改；磁盘改名成功但写库失败时改回原名；只改文件名称不改目录 — 来源：README「重命名」、ARCH §3.5；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs`、`Models/BatchRenameRules.cs`、`Services/SqliteLibraryStore.cs:670-686`（参照 `Tests/LibraryOrganizerTests.cs`、`Tests/BatchRenameRulesTests.cs`）
- [ ] P2-14 **批量重命名编排**：仅对库内文件；按传入的显示顺序；用 `BatchRenameRules` 计算全部目标名并在动第一个文件前统一校验（超长/非法整批拒绝）；跳过外部引用并计入 Skipped；单个文件失败改回原名并继续，记录错误项；成功/跳过/失败都计入进度 `(N, completed)`；返回 `BatchRenameResult` — 来源：README「重命名」、ARCH §3.5/§4.6；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs`（RenameMediaBatchAsync）、`Models/BatchRenameRules.cs`、`Models/BatchRenameResult.cs`、`Models/MediaOperationProgress.cs`（参照 `Tests/LibraryOrganizerTests.cs`）
- [ ] P2-15 **移出资源库（库内）**：库内文件删除物理文件并删条目（走回收站，不永久删除）；磁盘上已不存在的库内文件直接删条目；文件存在但删除失败（被占用等）保留条目并记录失败提示；删除不触碰外部引用 — 来源：README「移出资源库」、ARCH §3.6；验证：集成测试（平台层可注入假回收站）+ 人工回归；旧实现：`Services/LibraryOrganizer.cs:671-737`、`Models/MediaRemovalResult.cs`
- [ ] P2-16 **移出资源库（外部引用）**：外部引用只删除数据库条目，从不触碰磁盘文件 — 来源：README「移出资源库」、ARCH §3.6；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs:671-737`
- [ ] P2-17 **移出流程编排**：文件删除结果中的可移除 id 交 `RemoveMediaAsync` 删记录后刷新视图/标签/文件夹树；确认对话框在主窗口完成；文件夹删除产生的缩略图删除与单条移出的缓存残留语义见 `docs/DATA_COMPATIBILITY.md` §1.2 — 来源：ARCH §3.6/§5.7；验证：集成测试；旧实现：`ViewModels/MainViewModel.cs:985`、`Services/LibraryOrganizer.cs`
- [ ] P2-18 **丢失文件检查**：每会话每个 `(location_kind, storedPath)` 只在后台检查一次（批量 48）；仅显式打开/刷新时上报进度 `已检查/待检查`，搜索/换排序等重新加载不上报；不存在的项置 `IsMissing`（运行时状态，不写库）；丢失项仍可移出/删除文件夹；文件恢复后再次显式刷新可恢复显示 — 来源：README「移出资源库…丢失文件标记」、ARCH §3.6/§4.6/§7；验证：集成测试 + Rune headless 测试；旧实现：`ViewModels/BrowseViewModel.cs:23,279,1170-1249`、`ViewModels/MediaItemViewModel.cs:72-73,113-120`（参照 `Tests/BrowseMissingProgressTests.cs`）
- [ ] P2-19 **文件被修改的旧版实际行为（待确认差异）**：缩略图按媒体文件 mtime 是否晚于缩略图（含 1 秒容差）重新生成；`UpdateFileStateAsync`（更新 `size_bytes`/`modified_at`）与“文件修改后重新提取元数据”在归档源码中**未发现应用内调用点**（`DetailViewModel` 仅在 `media_metadata` 无行时提取；已有行不重取）——新实现按旧版实际行为对齐还是补齐 `ARCH §3.6` 描述，**待确认**并记录结论 — 来源：ARCH §3.6（与源码存在差异）、`legacy/wpf/README.md` 环境要求；验证：集成测试（结论确定后补充）；旧实现：`Services/ThumbnailService.cs:26,341-359`、`Services/SqliteLibraryStore.cs:609-635`、`ViewModels/DetailViewModel.cs:335-371`
- [ ] P2-20 **顶层文件夹手动排序服务**：置顶操作把选中顶层文件夹排到最前、其余保持相对顺序；按当前显示顺序重写整份 `folder_order`；当前按名称排序时置顶自动切到手动排序；重命名顶层文件夹保留其位置（先更新记录）；删除顶层文件夹移除其记录；无记录文件夹排在后面；显示时忽略不存在记录；子文件夹/汇总节点/引用文件夹不可置顶 — 来源：README「顶层文件夹手动排序」、ARCH §3.5；验证：集成测试 + Rust 单元测试；旧实现：`ViewModels/FolderTreeViewModel.cs:108-125`、`ViewModels/FolderTreeRules.cs`、`ViewModels/MainViewModel.cs:494-630,1810-1887`、`Services/SqliteLibraryStore.cs:755-858`（参照 `Tests/FolderTreeViewModelTests.cs`）
- [ ] P2-21 **自然排序**：与资源管理器一致的数字按数值比较（`2月` 在 `10月` 前）；用于文件夹树各层、MoveTo 弹窗树、标签分组与组内标签；名称排序切换不改写 `folder_order` 记录 — 来源：README「文件夹整理/标签分组」、ARCH §3.5/§4.4；验证：Rust 单元测试 + 集成测试；旧实现：`Helpers/NaturalStringComparer.cs`、`ViewModels/FolderTreeRules.cs`、`ViewModels/TagGroupRules.cs`

### 2.3 缩略图（`ThumbnailService` / `ThumbnailCache` / 生成器）

- [ ] P2-22 **缓存路径、命名、格式与新鲜度**：`<库>/.frameshelf/thumbnails/<id>.jpg`；临时文件 `<id>.<guid:N>.tmp` 原子替换；JPEG；≤480 框不放大；媒体缺失返回无；`mediaWrite - thumbWrite <= 1s` 视为新鲜；命中时后台更新访问时间并检查上限；格式/上限细节见 `docs/DATA_COMPATIBILITY.md` §1.2 — 来源：README「缩略图网格」、ARCH §5.2、PLAN §2.4；验证：集成测试；旧实现：`Services/ThumbnailService.cs`、`Services/ThumbnailCache.cs`（参照 `Tests/ThumbnailServiceTests.cs`、`Tests/ThumbnailCacheTests.cs`）
- [ ] P2-23 **生成优先级与生成器细节**：Shell 优先（专用单 STA 线程、`SIIGBF_THUMBNAILONLY` 先取缓存再允许提取、排除正方形图标、30s 超时）；视频兜底 libmpv（无窗口实例 `vo=image`，先 start=1 再 start=0，`scale` 限制 480 方框且不放大，JPEG 质量 85，30s 超时与取消；已移除外部 ffmpeg 依赖）；图片兜底 Skia（采样解码、EXIF/比例、白底、JPEG 质量 85）；失败/空文件不写最终文件 — 来源：README「缩略图网格」、ARCH §5.2；验证：集成测试 + 人工回归；旧实现：`Services/ThumbnailService.cs:248-270`、`Services/ShellThumbnailGenerator.cs`、`Services/FfmpegThumbnailGenerator.cs`、`Services/SkiaImageThumbnailGenerator.cs`（参照 `Tests/ThumbnailGeneratorTests.cs`）
- [ ] P2-24 **串行化、in-flight 合并与播放占用延后**：整个缩略图服务同一时刻只生成一张（含 libmpv 截帧）；同一记录并发请求共享一个任务、完成后移除；目标媒体正在预览播放时等待 `WaitWhilePlayingAsync`，取得锁后若又开始播放则释放锁重等；暂停不释放占用，只有停止/结束/出错/切换才放行 — 来源：README「机械硬盘友好的读取调度」、ARCH §5.2/§5.4、PLAN §2.4；验证：集成测试；旧实现：`Services/ThumbnailService.cs:34-37,111-182`、`Services/MediaPlaybackCoordinator.cs`（参照 `Tests/ThumbnailServiceTests.cs`）
- [ ] P2-25 **缓存上限与 LRU 清理**：上限取 `thumbnailCacheLimitBytes`（每库独立；≤0 不清理；默认 1 GiB）；打开资源库时后台检查、命中时后台检查、生成新缩略图后检查；仅统计顶层 `.jpg`；超限按 `LastAccessUtc` 升序（同时间按路径 Ordinal）删到 ≤ 上限×0.9；访问时间写文件、距上次 ≥1 分钟才写；删除失败保留；内存跟踪目录大小避免每次枚举 — 来源：README「缩略图网格」、ARCH §5.2；验证：集成测试；旧实现：`Services/ThumbnailCache.cs`、`Services/ThumbnailService.cs:102-108,230,273-300`、`ViewModels/MainViewModel.cs:1378-1379`（参照 `Tests/ThumbnailCacheTests.cs`、`Tests/ThumbnailServiceTests.cs`）
- [ ] P2-26 **UI 加载侧缓存与取消**（旧版 `ThumbnailLoader` 语义）：约 4 路并发、按可见性取消、约 300 张解码图 LRU；缺失/失败不重复请求；查询在后台线程；只对可见卡片请求缩略图 — 来源：ARCH §5.2、PLAN §2.3；验证：Rust 单元测试 + Rune headless 测试；旧实现：`Helpers/ThumbnailLoader.cs`、`ViewModels/BrowseViewModel.cs:808,1150`
- [ ] P2-27 **缩略图删除与旧缓存复用**：删除文件夹时删除被删媒体 id 对应的 `<id>.jpg`（失败忽略）；单条/批量移出不主动删缓存；新实现能直接复用旧版生成的缩略图文件（按命名与 mtime 判定） — 来源：PLAN §1.3 门禁 1、§2.4；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs:664-665,762-779`、`Services/ThumbnailService.cs:361-364`

### 2.4 元数据与时长索引（`MediaInfoMetadataService` / `MetadataIndexer` / `VideoDurationReader`）

- [ ] P2-28 **MediaInfo 元数据提取**：读取宽、高、时长、视频编码、音频编码、整体码率、帧率；图片在 MediaInfo 未给宽高时用 SkiaSharp 读编码头；失败返回 null 不抛；数值合法范围校验（如帧率上限，参照旧实现）；分析异步/可取消 — 来源：README「详细信息」、ARCH §5.3、ROADMAP Phase 4；验证：集成测试（真实小样本）；旧实现：`Services/MediaInfoMetadataService.cs`、`Helpers/SkiaImageLoader.cs`（参照 `Tests/MediaInfoMetadataServiceTests.cs`）
- [ ] P2-29 **VideoDurationReader 语义（共用读取实现）**：分析前先等待播放占用释放；文件不存在不写行返回 false；提取异常/无结果写入全空元数据行（仅 `extracted_at`），返回是否有正时长；索引器与查重都调用同一实现 — 来源：ARCH §5.3 末尾、§5.7 第 1 步；验证：集成测试；旧实现：`Services/VideoDurationReader.cs:27-80`
- [ ] P2-30 **后台时长索引（`MetadataIndexer`）**：只在「时长」排序下运行；范围 = 当前选中库内文件夹（不含子文件夹）；「全部媒体」「外部引用」不启动；按批 24 条 + id 游标查询从未有元数据行的视频；逐个读取，两次读取之间留短空隙；读取延后于播放占用；进度事件回创建线程；`Stop()` 取消且剩余保持待处理；`Dispose()` 释放；切排序/汇总节点立即停止并清空进度；切文件夹/导入完成/刷新继续 — 来源：README「视频时长后台索引」、ARCH §4.3/§5.3、ROADMAP Phase 5.1；验证：集成测试；旧实现：`Services/MetadataIndexer.cs`、`ViewModels/MetadataIndexRules.cs`、`Services/VideoDurationReader.cs`（参照 `Tests/MetadataIndexerTests.cs`、`Tests/MetadataIndexRulesTests.cs`）
- [ ] P2-31 **详情按需提取**：详情区只分析当前选中单个文件；若 `media_metadata` 无行且文件存在则提取并写库，已有行直接读取；缺失文件不提取 — 来源：ARCH §5.3；验证：集成测试；旧实现：`ViewModels/DetailViewModel.cs:335-371`
- [ ] P2-32 **查重时长补齐**：先用 `CountVideosWithoutMetadataAsync` 得到待读数量，再按 id 游标分批 24 取出交给 `VideoDurationReader.EnsureMetadataAsync`，进度阶段 `MeasuringDurations` 报告 N/M；只有补齐完成后才进入查询过滤 — 来源：ARCH §5.7 第 1 步、README「按时长查重」；验证：集成测试；旧实现：`Services/DuplicateScanService.cs:127-198`、`Services/VideoDurationReader.cs`（参照 `Tests/DuplicateScanServiceTests.cs`）

### 2.5 查重服务（`DuplicateScanService` / 手动分组）

- [ ] P2-33 **查重四步流程**：① 补齐时长（P2-32）；② `QueryVideoDurationsAsync` 查范围内视频，后台检查文件存在，已丢失与读不出时长分别计数、不参与比对但不静默消失；③ 画面比对（可关闭）：对候选取缩略图（共用缓存、必要时生成）、解码 9×8 灰度 dHash、失败留空计数，阶段 `ComparingThumbnails` 报告进度；④ 两级分组（时长锚点 + 组内画面）并给出建议保留/默认勾选 — 来源：ARCH §5.7、README「按时长查重/查重的画面比对」；验证：集成测试；旧实现：`Services/DuplicateScanService.cs`、`ViewModels/DuplicateScanRules.cs`、`Services/ThumbnailFingerprint.cs`（参照 `Tests/DuplicateScanServiceTests.cs`、`Tests/DuplicateScanRulesTests.cs`）
- [ ] P2-34 **查重选项行为**：`ToleranceMs` 默认 1000、`IncludeSubfolders` 默认 false、`CompareThumbnails` 默认 true；改变容差只对上次候选重新分组不重新读盘；改变范围/切换比对画面/重新扫描才重新扫描；关闭比对画面退回按时长单组且不生成缩略图 — 来源：ARCH §4.7/§5.7、README「按时长查重」；验证：集成测试；旧实现：`Models/DuplicateScanModels.cs:21-38`、`ViewModels/DuplicateVideosDialogViewModel.cs`、`Services/DuplicateScanService.cs`
- [ ] P2-35 **查重手动分组规则**：手动组保存成员 id 与保留项 id；重建结果时先从自动组摘除成员（自动组可能降级为单条或消失），再按组内最短时长插回自动组之间（落在所选文件最上面一行位置，时长相同排自动组前）；`KeepId` 不在成员中或未指定时按组内最大文件重选；成员不存在自动丢弃、不足 2 人消失；合并后默认勾选同组非保留项；`SetKeep` 改保留项后重新套用使勾选交换；容差调整/重扫后仍保留；`IsSelected` 与 `IsChecked` 互不影响 — 来源：ARCH §4.7/§5.7 最后段、README「查重的手动分组」；验证：Rust 单元测试 + 集成测试；旧实现：`ViewModels/DuplicateVideosDialogViewModel.cs`（ApplyManualGroups 等）、`ViewModels/DuplicateGroupViewModel.cs`、`DuplicateItemViewModel.cs`（参照 `Tests/DuplicateVideosDialogViewModelTests.cs`）
- [ ] P2-36 **查重结果移出编排**：把勾选副本交给主窗口确认后走 `DeleteMediaFilesAsync`（回收站）→ `RemoveMediaAsync` 删记录 → 重新加载视图；必须在查重窗口关闭、第二播放器释放之后执行；可在窗口内调用「定位到浏览区」关闭窗口并选中该视频 — 来源：ARCH §4.7/§5.7 最后段；验证：集成测试 + 人工回归；旧实现：`ViewModels/DuplicateVideosDialogViewModel.cs`、`ViewModels/MainViewModel.cs`、`Services/DuplicateScanService.cs`

### 2.6 Phase 2 测试

- [ ] P2-37 **服务/规则测试迁移与临时目录集成测试**：迁移对应服务与 ViewModel 规则测试（预计 ~200 个）；补齐用临时目录完整跑通「导入 → 浏览查询 → 重命名/移动 → 查重 → 移出」的集成测试；`MediaPlaybackCoordinator` 行为测试 — 来源：PLAN Phase 2；验证：Rust 单元测试 + 集成测试；旧实现：`Tests/` 中 `ImportServiceTests.cs`、`ImportDialogViewModelTests.cs`、`LibraryOrganizerTests.cs`、`ThumbnailServiceTests.cs`、`ThumbnailCacheTests.cs`、`ThumbnailGeneratorTests.cs`、`MetadataIndexerTests.cs`、`MetadataIndexRulesTests.cs`、`MediaInfoMetadataServiceTests.cs`、`DuplicateScanServiceTests.cs`、`DuplicateScanRulesTests.cs`、`DuplicateVideosDialogViewModelTests.cs`、`BrowseDropTests.cs`、`PreviewSelectionTests.cs` 等

---

## Phase 3 — Rune 界面与交互

对应旧代码：`App.xaml(.cs)`、`AppServices.cs`、`Views/*`、`ViewModels/*`、`Themes/Theme.xaml`、`Helpers/*`。要求：所有界面状态由 `frameshelf-ui` 的 `AppState`/状态机持有，视图函数直接读取；长任务在 UI 线程外执行；高频值使用 `Live`/`LiveText`，大列表用虚拟化（PLAN §2.3）。

### 3.1 应用外壳与启动

- [ ] P3-01 **AppSpec、窗口注册与多窗口**：注册主窗口与查重次窗口；查重窗口拥有独立预览实例（第二个播放器），关闭即释放；主窗口与查重窗口的状态同步策略明确（共享或独立状态 + 消息） — 来源：PLAN Phase 3/§2.4；验证：Rune headless 测试 + 人工回归；旧实现：`App.xaml.cs`、`Views/MainWindow.xaml`、`Views/DuplicateVideosDialog.xaml(.cs)`、`Services/DialogService.cs`
- [ ] P3-02 **启动流程（`on_ready`）**：支持 `--library <path>`/`--library=<path>`；无参数时自动打开最近访问的资源库；无最近/无参数显示空状态提示；打开失败通过状态栏/提示显示不崩溃；单实例/窗口激活行为符合预期 — 来源：README「启动时自动打开最近访问的资源库」「快速开始」、ARCH §3.3、PLAN Phase 3；验证：Rune headless 测试；旧实现：`App.xaml.cs`、`ViewModels/MainViewModel.cs:189-218,1752-1760`、`Helpers/WindowActivation.cs`
- [ ] P3-03 **退出清理**：窗口关闭时保存布局设置、取消库令牌、停止时长索引、分离浏览区、释放存储、释放缩略图加载器、停止并释放播放器 — 来源：ARCH §5.4、PLAN Phase 3；验证：Rune headless 测试 + 人工回归；旧实现：`ViewModels/MainViewModel.cs:220-240`、`Views/MainWindow.xaml.cs:58-69,148-149`
- [ ] P3-04 **切换/打开/刷新资源库流程**：标题显示 `FrameShelf — 库名`；打开/刷新时加载文件夹、媒体、标签，检查丢失文件（显式刷新显示进度并清空已检查缓存）；保留/重置选择与滚动；切换资源库时停播并刷新树/标签/浏览区、清空标签折叠状态；打开资源库后更新最近列表并后台检查缩略图上限 — 来源：ARCH §3.3/§4/§5.4、README「长任务进度条」；验证：Rune headless 测试 + 集成测试；旧实现：`ViewModels/MainViewModel.cs:1358-1404`、`ViewModels/BrowseViewModel.cs:268-299`、`Views/FolderTreeView.xaml.cs`

### 3.2 主题、组件与无障碍

- [ ] P3-05 **主题 token 与中文界面文本**：`Theme.xaml` 的颜色、字体、间距、边框、控件状态迁为 Rune token/Kit；界面中文文案与旧版一致；进度条模板包含确定态与不确定态动效（`PART_Indicator`/`PART_Indeterminate`） — 来源：PLAN Phase 3/§2.4、ARCH §4.6；验证：人工回归（快照评审）+ Rune headless 结构断言；旧实现：`Themes/Theme.xaml`
- [ ] P3-06 **通用组件**：按钮、输入框、下拉框、复选、滑块、树行、卡片、星级评分（0–5）、标签块（可移除 ×）、进度条、对话框骨架；控件状态与禁用规则（如 Busy 时命令禁用） — 来源：PLAN Phase 3；验证：Rune headless 测试；旧实现：`Views/*.xaml`、`ViewModels/StarViewModel.cs`、`Converters/CommonConverters.cs`
- [ ] P3-07 **无障碍与测试锚点**：主要控件补 `role`/`label`/`key`，作为 headless 断言稳定锚点；键盘焦点可见；控件 key 命名规范避免列表/对话框冲突 — 来源：PLAN §2.4；验证：Rune headless 测试；旧实现：`Views/*.xaml`（对照既有 AutomationProperties/Name 语义）

### 3.3 主窗口三栏布局与状态栏

- [ ] P3-08 **三栏 + 上下区域布局**：左上文件夹树 / 左下标签管理 / 中间资源浏览 / 右上预览播放 / 右下元数据·标签·评分 / 工具栏 / 状态栏；默认三栏约 20.06% / 50.62% / 29.32%，上下 6:4；最小尺寸左右栏 140/300、中间 320、上下行 90/110/120 — 来源：README「三栏界面」、ARCH §4.1、`Views/MainWindow.xaml:180-241`；验证：Rune headless 测试 + 人工回归；旧实现：`Views/MainWindow.xaml`、`Views/MainWindow.xaml.cs`
- [ ] P3-09 **分隔条拖拽与比例持久化**：拖动改相邻区域星号权重并按权重换算比例；窗口缩放按比例伸缩；窗口窄于最小宽度时按最小宽度重分配剩余空间、不把右栏裁到窗口外；关闭写回 `leftColumnRatio`/`rightColumnRatio`/`leftTopRatio`/`rightTopRatio`，重启恢复；保存星号权重而非渲染宽度；默认回退与 Normalize 一致 — 来源：README「三栏界面」、ARCH §4.1；验证：Rune headless 测试 + 人工回归；旧实现：`Views/MainWindow.xaml.cs:47-55,184-252`、`Models/ColumnRatios.cs`
- [ ] P3-10 **主窗口尺寸/位置/最大化恢复**：最小 900×480；宽高夹到最小与主屏工作区；保存位置仅当窗口矩形与虚拟屏幕相交才采用，否则在主屏工作区居中；最大化时保存 `RestoreBounds` 且下次恢复最大化；恢复时窗口在屏幕外/无效位置有兜底 — 来源：ARCH §3.5、`Views/MainWindow.xaml:14-15`、`Views/MainWindow.xaml.cs:151-200,254-266`；验证：Rune headless 测试 + 人工回归（多显示器/DPR）；旧实现：`Views/MainWindow.xaml.cs:151-200,254-266`、`Helpers/WindowSizeRules.cs`
- [ ] P3-11 **工具栏与入口**：显示资源库名称；新建/打开/导入/刷新/重命名/移动/移出/查重入口；未打开资源库时中间显示“新建资源库/打开资源库”入口；命令可用性（无库/未选中/汇总节点/查重范围等）正确 — 来源：ARCH §4、README「快速开始」；验证：Rune headless 测试；旧实现：`Views/MainWindow.xaml`、`ViewModels/MainViewModel.cs`
- [ ] P3-12 **状态栏进度与提示**：状态栏左下只有一个进度位置（进度条+文字）紧邻状态提示文本；右侧快捷键提示；显式命令（移动/移出/删除文件夹/打开刷新）优先于后台时长读取；后台时长读取进度被遮住但继续，命令结束恢复最新进度；有总数用确定进度，无法逐个推进（删除文件夹/树遍历/查询）用不确定进度；不并排堆叠 — 来源：README「长任务进度条」、ARCH §4.6；验证：Rune headless 测试；旧实现：`ViewModels/MainViewModel.cs`（StatusProgress*）、`Views/MainWindow.xaml`、`Themes/Theme.xaml`

### 3.4 文件夹树

- [ ] P3-13 **文件夹树展示**：多层级、空文件夹也显示；默认全部折叠；展开状态在刷新（导入/重命名/删除/移动）后保留；被选中文件夹的上级路径自动展开；每个文件夹计数只统计直接包含的媒体；引用文件归「外部引用」节点并按原文件夹层级展示 — 来源：README「文件夹整理」、ARCH §3.5/§4；验证：Rune headless 测试；旧实现：`Views/FolderTreeView.xaml(.cs)`、`ViewModels/FolderTreeViewModel.cs`、`FolderNodeViewModel.cs`、`FolderTreeRules.cs`
- [ ] P3-14 **点击文件夹筛选**：选中库内文件夹只显示该文件夹直接包含的媒体（不含子文件夹）；「全部媒体」「外部引用」为汇总节点；文件夹树筛选与浏览查询联动 — 来源：README「文件夹整理」、ARCH §3.5/§5.1；验证：Rune headless 测试 + 集成测试；旧实现：`ViewModels/FolderTreeViewModel.cs`、`ViewModels/BrowseViewModel.cs`（参照 `Tests/BrowseFolderFilterTests.cs`）
- [ ] P3-15 **新建/重命名/删除文件夹 UI**：「新建文件夹」按钮在选中文件夹或根下创建；F2/右键重命名文件夹；Delete/标题栏按钮删除文件夹并先提示受影响媒体数；名称/重名错误就地提示；目标树节点选中保持 — 来源：README「文件夹整理/重命名」、ARCH §3.5；验证：Rune headless 测试 + 人工回归；旧实现：`Views/FolderTreeView.xaml(.cs)`、`ViewModels/MainViewModel.cs`、`Views/TextPromptDialog.xaml(.cs)`
- [ ] P3-16 **顶层排序 UI 与「置顶」**：文件夹面板「排序」下拉框在「按名称排序」/「手动排序」间切换；右键菜单「置顶」仅顶层库内文件夹可用（其它节点禁用）；名称排序时置顶自动切到手动排序；切换/置顶只重排顶层节点对象不变、不重新查询数据库、保留展开与选中状态；切名称再切回手动仍保留原手动顺序 — 来源：README「顶层文件夹手动排序」、ARCH §3.5；验证：Rune headless 测试；旧实现：`Views/FolderTreeView.xaml(.cs)`、`ViewModels/FolderTreeViewModel.cs:108-125`、`ViewModels/FolderTreeRules.cs`（参照 `Tests/FolderTreeViewModelTests.cs`）
- [ ] P3-17 **文件夹树选中滚动**：选中节点只滚到可见（已完整可见不动），异常滚动行为回归见 H-05、H-15 — 来源：ARCH §3.5/§4.8；验证：Rune headless 测试；旧实现：`Helpers/TreeScroll.cs`、`Views/FolderTreeView.xaml.cs`、`Themes/Theme.xaml`（PART_Header）
- [ ] P3-18 **定位到文件夹**：详情面板「文件夹」点击后浏览区切到该文件所在文件夹并选中文件；左侧文件夹树同步选中、展开所有父级、滚动到可见；搜索/评分/标签筛选保持不变；库根目录文件只显示「资源库根目录」不可点击；状态栏说明跳转结果；跳转后必须重新应用时长索引范围；查重窗口「定位到浏览区」复用同一路径（通常只选中与滚动不改筛选） — 来源：README「定位到文件夹」、ARCH §4.8；验证：Rune headless 测试；旧实现：`ViewModels/RevealRules.cs`、`ViewModels/DetailViewModel.cs:320`、`ViewModels/MainViewModel.cs`（RevealInBrowserAsync）、`Views/FolderTreeView.xaml.cs`、`Helpers/TreeScroll.cs`（参照 `Tests/RevealRulesTests.cs`）
- [ ] P3-19 **「移动到…」目标树**：弹窗内文件夹树与左栏同一套 `FolderTreeRules`（同层含顶层自然排序、默认折叠）；根节点展开以便看到顶层文件夹；打开时自动选中并展开文件原来所在文件夹（多选取主选、外部引用不计，与当前树选中无关），并在首次渲染后滚动到可见（已可见不动） — 来源：README「文件夹整理」、ARCH §3.5；验证：Rune headless 测试；旧实现：`Views/MoveToDialog.xaml(.cs)`、`ViewModels/MoveToDialogViewModel.cs`（参照 `Tests/MoveToDialogViewModelTests.cs`）

### 3.5 标签管理与选择器

- [ ] P3-20 **标签管理面板**：左下「标签管理」按分组折叠列出标签及各媒体数量；分组标题可折叠并显示分组内标签数；无分组时保持无标题平铺列表；未分组排最后；分组按名称自然排序、组内按名称排序；折叠状态刷新后保留、切换资源库时清空 — 来源：ARCH §4.4；验证：Rune headless 测试；旧实现：`Views/TagManagerView.xaml(.cs)`、`ViewModels/TagManagerViewModel.cs`、`TagRowViewModel.cs`、`TagGroupNodeViewModel.cs`、`TagGroupRules.cs`
- [ ] P3-21 **标签与分组管理操作**：新建标签（可选「添加到」选择框指定分组，默认未分组、无分组时不显示、选择保留、新建后自动展开该分组）；重命名/删除标签（重名不区分大小写；删除前提示受影响文件数，移除所有关联）；「＋ 分组」新建分组、分组标题右侧重命名/删除（删除只把其中标签变未分组）；标签右键「移到分组 ▸」只列其他分组（已归组时含“未分组”，不列当前分组），选中立即移动 — 来源：README「视频评分与标签」「标签分组」、ARCH §4.4；验证：Rune headless 测试 + 人工回归；旧实现：`Views/TagManagerView.xaml(.cs)`、`ViewModels/TagManagerViewModel.cs`、`TagGroupRules.cs`、`TagMoveTargetViewModel.cs`、`TagGroupOptionViewModel.cs`（参照 `Tests/TagGroupRulesTests.cs`）
- [ ] P3-22 **添加标签选择框**（`TagPickerDialog`）：模态；带搜索框；默认隐藏“已添加”的标签，可勾选“显示已添加的标签”；多选媒体时部分选中项带有的标签标「部分已添加」，仍可勾选补全；按分组列出、分组标题可折叠；搜索时自动展开所有分组，匹配标签名或分组名，只显示有匹配标签的分组；只能从已有标签选择不能随手创建；勾选后一次添加 — 来源：README「标签分组」「视频评分与标签」、ARCH §4.4；验证：Rune headless 测试；旧实现：`Views/TagPickerDialog.xaml(.cs)`、`ViewModels/TagPickerDialogViewModel.cs`、`TagPickerGroupViewModel.cs`、`TagPickerItemViewModel.cs`（参照 `Tests/TagPickerDialogViewModelTests.cs`）
- [ ] P3-23 **详情区标签块**：已添加标签以可移除 × 的标签块显示；多选时显示所有选中项标签的并集，共有标签正常显示、部分选中项才有的标签块标注「（部分）」；点标签块 × 从所有选中项移除该标签；未选择/无标签提示文案；标签区域不直接平铺全部可用标签 — 来源：ARCH §4.4；验证：Rune headless 测试；旧实现：`Views/DetailView.xaml(.cs)`、`ViewModels/DetailViewModel.cs`、`ViewModels/TagAssignmentViewModel.cs`

### 3.6 资源浏览区

- [ ] P3-24 **浏览工具条与筛选提示**：搜索框（文件名子串）、排序、评分筛选、标签筛选、缩放、清除筛选；显示当前筛选条件与结果数量；无匹配显示“没有符合筛选条件的媒体”；「清除筛选」一键重置筛选 — 来源：README「按文件夹、评分、标签、文件名筛选与排序」、ARCH §4.3；验证：Rune headless 测试；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseViewModel.cs`、`BrowseOptions.cs`、`TagFilterItemViewModel.cs`
- [ ] P3-25 **评分筛选与标签筛选**：评分筛选「不限 / 仅未评分 / N 星及以上（1–5）」；标签筛选从已有标签多选、默认同时满足（All）可切满足任一（Any）；与文件夹树、搜索、排序按 AND 组合 — 来源：ARCH §4.3；验证：Rune headless 测试 + 集成测试；旧实现：`ViewModels/BrowseViewModel.cs`、`TagFilterItemViewModel.cs`、`Models/MediaQuery.cs`
- [ ] P3-26 **排序 UI 与随机排序**：排序字段：文件名、大小、时长、修改时间、评分、导入时间、随机；可切升降序；选「随机」时降序复选框禁用；工具栏「随机」按钮每次换新种子（再点同一下拉选项不触发变化，由按钮承担“再来一次”）；同一随机种子在重命名/改标签/输入搜索词等重新查询时保持顺序；换排序/筛选/刷新不改变已打乱结果（除切到非随机再切回或点随机） — 来源：README「随机排序」、ARCH §4.3；验证：Rune headless 测试；旧实现：`ViewModels/BrowseViewModel.cs`、`BrowseOptions.cs`、`Services/SqliteLibraryStore.cs:254-299`（参照 `Tests/BrowseSortTests.cs`）
- [ ] P3-27 **虚拟化缩略图网格**：只挂载/请求可见卡片，按行虚拟化；每行 2–10（默认 5）；卡片宽度 = 中间栏可用宽度 ÷ 每行数量（扣间距），无上限；卡片间距固定 12 像素（最后一张也带），整行不超可用宽度、最右列不裁切；480 像素缩略图放大显示；大列表滚动不卡顿 — 来源：README「缩略图网格」、ARCH §4.2、PLAN §2.3；验证：Rune headless 测试 + 性能基准；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseViewModel.cs`、`MediaRowViewModel.cs`、`MediaItemViewModel.cs`（参照 `Tests/BrowseCardMetricsTests.cs`）
- [ ] P3-28 **缩放交互**：滑块 + Ctrl+滚轮缩放；每行 10 到 2；不带 Ctrl 的滚轮每格固定移动一行（触控板细分滚动累积到整行再移动）；缩放只改每行数量与卡片大小，不改筛选/排序/选中，保持滚动位置；缩放级别写回 `itemsPerRow` 并保存 — 来源：README「资源浏览缩放」、ARCH §4.2；验证：Rune headless 测试；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseViewModel.cs:54,1051-1056`、`Models/BrowseZoom.cs`（参照 `Tests/BrowseZoomTests.cs`）
- [ ] P3-29 **选中与键盘导航**：单选预览、Ctrl/Shift 多选与锚点、方向键移动选择、Home/End、PageUp/PageDown、Ctrl+A、Enter/双击用默认程序打开、Delete 移出、F2 重命名（多选走批量）、Ctrl+M 移动到；方向键路由在输入框/下拉框/缩放滑块聚焦时归控件；视频播放时的方向键/`[ ]` 规则见 P3-42 与 H-27 — 来源：README「快速开始」「方向键」、ARCH §4、ROADMAP Phase 3；验证：Rune headless 测试；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseViewModel.cs`、`Views/MainWindow.xaml.cs:75-128`（参照 `Tests/BrowseRenameKeyTests.cs`、`Tests/BrowseSortTests.cs`）
- [ ] P3-30 **列表重建滚动保持**：删除/重命名/移动/导入/刷新以及后台重新排序后，顶部那一行恢复到原位，滚动不跳回；靠近底部删除/重命名时滚动条不往前跳；后台重排把锚定在原来顶部条目上；行列表整体替换而非逐项追加 — 来源：ARCH §4.2/§7；验证：Rune headless 测试；旧实现：`Views/BrowseView.xaml.cs`（`ScrollToRowRequested`）、`ViewModels/BrowseViewModel.cs`
- [ ] P3-31 **浏览区空/加载/错误/缺失状态**：加载状态、错误占位、空状态、缺失文件占位样式；缺失项不显示缩略图；拖入文件高亮覆盖层（见 P3-32） — 来源：ROADMAP Phase 2、ARCH §3.6；验证：Rune headless 测试；旧实现：`Views/BrowseView.xaml:38-46,294-355`、`ViewModels/BrowseViewModel.cs`、`MediaItemViewModel.cs`
- [ ] P3-32 **拖入覆盖层与导入入口**：拖入时按 `BrowseDropRules` 过滤显示覆盖层（默认目标文件夹、松开后在导入窗口选择方式的提示）；不支持项显示禁止光标且不显示覆盖层；`DropArea` 必须有可命中的透明背景；`DragLeave` 延迟约 150ms 收起且此后任意拖动事件取消收起；松开后打开导入窗口并带入 `initialSources`（文件作为单文件来源、文件夹作为文件夹来源保留子目录结构），目标文件夹默认为树中选中库内文件夹（「全部媒体」/「外部引用」/引用方式分组回退根目录），不改变来源类型；导入完成后刷新树/标签/浏览并重定索引范围 — 来源：README「拖放导入」、ARCH §3.4；验证：Rune headless 测试 + 人工回归；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseViewModel.cs`（HandleDrop）、`ViewModels/BrowseDropRules.cs`、`ViewModels/ImportDialogViewModel.cs`（参照 `Tests/BrowseDropTests.cs`）

### 3.7 预览与播放界面

- [ ] P3-33 **静态图片预览**：Skia 按面板尺寸降采样解码（长边 ≤4096）并做 EXIF 方向校正；适应面板显示；滚轮缩放最多 8 倍、拖动平移、双击在适应与原始尺寸间切换；缩放/平移不整树重建（高频 `Live`） — 来源：README「右侧图片大图预览」、ARCH §5.4、PLAN §2.4；验证：Rune headless 测试 + 人工回归；旧实现：`Helpers/SkiaImageLoader.cs`、`Views/PreviewView.xaml(.cs)`、`ViewModels/PreviewViewModel.cs`
- [ ] P3-34 **动图预览**：`gif/webp/png(APNG)/avif` 先尝试按动图解码，选中后自动播放；单帧仍走静态图片；`SKCodec` 顺序解码叠加到上一帧画布（正确支持局部更新与 disposal）；帧间隔取自 delay，<20ms 按 100ms；按循环次数播放（无限循环一直播）；播完停最后一帧；预览标题栏「暂停动图/播放动图」，暂停保留位置、继续接着播；切换选中/关闭资源库/关闭窗口停止计时并释放全部帧；上限 300 帧/256 MB/长边 2048，超限先降分辨率、帧数超限截断 — 来源：README「右侧图片大图预览」、ARCH §5.4、PLAN §2.4；验证：Rune headless 测试 + 人工回归；旧实现：`Helpers/AnimatedImage.cs`、`Helpers/AnimatedImageLoader.cs`、`Views/PreviewView.xaml(.cs)`、`ViewModels/PreviewViewModel.cs`（参照 `Tests/AnimatedImageTests.cs`、`Tests/AnimatedImageLoaderTests.cs`）
- [ ] P3-35 **视频封面态与按需加载**：选中视频只显示封面缩略图、不创建/加载播放器；时长从 `media_metadata` 读取；只有点击播放才加载文件并开始播放；播放控制条（播放/暂停、停止、进度、时间、静音、音量）放在视频区域之外；`native_view` 区域不叠加 Rune 控件 — 来源：README「右侧图片大图预览」、ARCH §5.4、PLAN §2.4；验证：Rune headless 测试 + 人工回归；旧实现：`ViewModels/PreviewViewModel.cs`、`Views/PreviewView.xaml(.cs)`、`Services/MediaPlaybackCoordinator.cs`（参照 `Tests/PreviewSelectionTests.cs`、`Tests/PreviewShowTests.cs`）
- [ ] P3-36 **播放控制与状态机**：播放/暂停；停止释放播放占用、重置起点、恢复封面，再次播放从头；点击/拖动进度条跳转；播放结束/出错释放占用并提示错误；切换选中视频/切换资源库自动停止；暂停不释放占用；窗口关闭释放播放器 — 来源：README「右侧图片大图预览」、ARCH §5.4、PLAN §2.4；验证：Rune headless 测试（状态）+ 人工回归（实际画面/音频）；旧实现：`ViewModels/PreviewViewModel.cs`、`Views/PreviewView.xaml(.cs)`、`Services/MediaPlaybackCoordinator.cs`（参照 `Tests/PreviewSeekTests.cs`、`Tests/PreviewVolumeTests.cs`、`Tests/PreviewSelectionTests.cs`）
- [ ] P3-37 **倍速播放 UI 与规则**：预览标题栏「倍速」下拉框提供 0.5×、0.75×、1×、1.25×、1.5×、2×；播放中切换立即生效；换视频/换资源库不重置；选择写 `playbackRate` 并重启沿用；读到不在列表的值取最接近档；`[`/`]` 在相邻档位切换；变速不变调 — 来源：README「视频倍速播放」、ARCH §5.4、PLAN §2.4；验证：Rune headless 测试 + 人工回归；旧实现：`ViewModels/PreviewViewModel.cs:111,824-834`、`ViewModels/PlaybackRateOption.cs`、`Models/PlaybackRates.cs`（参照 `Tests/PlaybackRateTests.cs`、`Tests/PreviewPlaybackRateTests.cs`）
- [ ] P3-38 **进度标记 UI 与交互**：「＋ 添加标记」读取点击时播放进度并弹出备注输入框（可留空；取消不添加）；播放器未就绪（文件丢失/仍在打开）按钮不可用；标记显示为进度条上圆点与下方标记块（显示时间与备注，按进度排序，过多时标记条内滚动）；点击圆点或标记块跳转到对应进度并开始播放；✎ 编辑备注、× 删除标记；圆点只有自身大小不影响进度条其它位置点击；文件丢失时标记仍显示但点击只提示视频未就绪；查重窗口预览隐藏标记条且不读标记表 — 来源：README「视频进度标记」、ARCH §4.5/§4.7/§5.4；验证：Rune headless 测试 + 人工回归；旧实现：`Views/PreviewView.xaml(.cs)`、`ViewModels/PreviewViewModel.cs`、`ViewModels/MediaMarkerViewModel.cs`（参照 `Tests/PreviewMarkerTests.cs`、`Tests/MediaMarkerViewModelTests.cs`）
- [ ] P3-39 **视频快捷键与焦点归属**：`ShowVideoView` 后浏览区或预览区聚焦时 ←/→ 快退进 5 秒（钳制 0..时长）、↑/↓ 音量 5 步长（0–100，调高自动取消静音）、`[`/`]` 调倍速；进度条/音量条不抢焦点；倍速下拉框不取焦点、选择后焦点交回预览面板；其它下拉框/文本框/缩放滑块聚焦时方向键归控件；仅在无修饰键且上下文为浏览/预览时生效 — 来源：ARCH §5.4、`Views/MainWindow.xaml.cs:75-128`、PLAN §2.4；验证：Rune headless 测试 + 人工回归；旧实现：`Views/MainWindow.xaml.cs:75-128`、`ViewModels/PreviewViewModel.cs`、`Views/PreviewView.xaml(.cs)`（参照 `Tests/PreviewSeekTests.cs`、`Tests/PreviewVolumeTests.cs`、`Tests/PreviewPlaybackRateTests.cs`）

### 3.8 详情区

- [ ] P3-40 **详情信息展示**：文件信息（文件名、类型、大小、修改时间、扩展名、路径、库内/外部引用、所在文件夹）与视频/图片信息左右分列：宽/高、时长、视频编码、音频编码、码率、帧率；加载中/未知/无信息占位文案 — 来源：README「详细信息」、ARCH §4；验证：Rune headless 测试；旧实现：`Views/DetailView.xaml(.cs)`、`ViewModels/DetailViewModel.cs`
- [ ] P3-41 **星级评分**：0–5 星，0 表示未评分；单选与多选（批量设置）均可；写库并刷新浏览区显示；图标/文字状态一致 — 来源：README「视频评分（0–5 星）与标签」、ARCH §5.5、ROADMAP Phase 5；验证：Rune headless 测试 + 集成测试；旧实现：`Views/DetailView.xaml(.cs)`、`ViewModels/DetailViewModel.cs`、`ViewModels/StarViewModel.cs`
- [ ] P3-42 **评分备注**：右下评分行「评分备注」按钮打开多行输入框；保存 trim、最长 2000、留空清除；鼠标悬停显示备注内容（无备注提示点击添加）；已有备注时按钮显示小圆点；备注写 `settings.json` 的 `ratingNote`，全局唯一且与评分/资源库无关 — 来源：README「评分备注」、ARCH §5.5；验证：Rune headless 测试；旧实现：`Views/RatingNoteDialog.xaml(.cs)`、`Views/DetailView.xaml(.cs)`、`ViewModels/DetailViewModel.cs`、`Models/RatingNoteRules.cs`（参照 `Tests/RatingNoteRulesTests.cs`）

### 3.9 弹窗

- [ ] P3-43 **新建资源库弹窗**：选择目标文件夹与填写名称；校验错误就地提示；宽度固定、高度按内容自适应（不写死高度，按钮不被裁切）；创建成功后打开该库 — 来源：README「快速开始」、ARCH §3.5；验证：Rune headless 测试；旧实现：`Views/NewLibraryDialog.xaml(.cs)`、`ViewModels/NewLibraryDialogViewModel.cs`
- [ ] P3-44 **导入媒体弹窗**：来源列表（初始可带拖入/选来的来源）、添加文件/文件夹、移除来源；方式单选 +「本次导入：复制/剪切/仅登记引用…」提示行（剪切告警色）+「开始复制/开始剪切/开始登记引用」按钮；候选文件数量与总大小；目标文件夹选择；剪切开始前二次确认；导入中单选禁用；进度（「复制中 3/12」）与结果（「已复制 12 项」）使用实际执行方式动词；取消；错误/跳过/失败汇总 — 来源：README「导入媒体/拖放导入」、ARCH §3.4；验证：Rune headless 测试 + 人工回归；旧实现：`Views/ImportDialog.xaml(.cs)`、`ViewModels/ImportDialogViewModel.cs`、`Models/ImportModels.cs`（参照 `Tests/ImportDialogViewModelTests.cs`）
- [ ] P3-45 **移动到弹窗**：目标文件夹树（见 P3-19）；确认移动；结果/失败汇总与进度（状态栏“正在移动 3/12”）；数据库失败回滚文件位置（服务层 P2-12） — 来源：README「文件夹整理」、ARCH §3.5/§4.6；验证：Rune headless 测试；旧实现：`Views/MoveToDialog.xaml(.cs)`、`ViewModels/MoveToDialogViewModel.cs`（参照 `Tests/MoveToDialogViewModelTests.cs`）
- [ ] P3-46 **文本输入弹窗**（`TextPromptDialog`）：新建文件夹、重命名文件/文件夹/标签/分组、片段备注共用；宽度固定、高度自适应；空/非法/重名等校验错误提示 — 来源：ARCH §3.5；验证：Rune headless 测试；旧实现：`Views/TextPromptDialog.xaml(.cs)`
- [ ] P3-47 **查重结果窗口布局与呈现**：窗口最小 1000×640、可调大小；左结果列表 / 右预览栏按 `duplicatePreviewRatio`（默认 0.3134）分配，拖动分隔线关闭即写回；左栏顶部控件：容差选择（严格相同/±0.2/±0.5/±1，默认 ±1 秒并立即持久化）、「包含子文件夹」、「比对画面」、「重新扫描」、「取消扫描」、组摘要「疑似重复 N 组（M 个视频）」与「画面不同 K 个」；每组标题：锚点时长/容差/成员数/最大差/画面结论，可点击折叠展开；行内容：与浏览共用缓存缩略图、文件名、时长（0.1 秒）、分辨率、大小、所在文件夹、比建议保留小多少、建议保留/无重复标记、画面相似度；保留项蓝色底+左蓝条，待移出勾选红底+左红条，行边框只表示选中（预览中细蓝框、多选加粗蓝框）；右栏复用预览组件（第二播放器实例）；行缩略图进入可视区域时才请求 — 来源：README「按时长查重」、ARCH §4.7；验证：Rune headless 测试 + 人工回归；旧实现：`Views/DuplicateVideosDialog.xaml(.cs)`、`ViewModels/DuplicateVideosDialogViewModel.cs`、`DuplicateGroupViewModel.cs`、`DuplicateItemViewModel.cs`、`Services/DialogService.cs:170-203`（参照 `Tests/DuplicateVideosDialogViewModelTests.cs`）
- [ ] P3-48 **查重窗口阶段流与交互**：打开/重新扫描先采集时长（`MeasuringDurations` 显示「正在采集视频时长 N/M」和进度条，清空并隐藏结果区只显示该状态；取消采集不比对只说明已取消）；采集完成后默认画面比对（「正在比对画面 N/M」）；不显示上一轮或半途结果；选中行即切预览；↑/↓ 换行、Space 播放/暂停、←/→ 快进退、Esc 关闭；双击行用系统播放器打开；底部「定位到浏览区」「移出资源库」（勾选项交主窗口确认后回收站，窗口关闭/播放器释放后执行）；容差下拉等控件都在左栏不展开到视频上方 — 来源：README「按时长查重」、ARCH §4.7/§5.7；验证：Rune headless 测试 + 人工回归；旧实现：`Views/DuplicateVideosDialog.xaml(.cs)`、`ViewModels/DuplicateVideosDialogViewModel.cs`
- [ ] P3-49 **查重手动合并交互**：Ctrl/Shift 多选结果行（与浏览区一致：Ctrl 切换、Shift 选锚点到点击行一段）；点「合并所选」把候选按媒体 id 建成手动组（标题「长度 · 手动合并 · N 个」）；按组内最短时长插回结果列表（落在所选文件最上面一行位置，不跳顶部）；点「设为保留」把当前预览行设为保留项（取消勾选该行、同组其余自动勾选待移出）；「取消合并」恢复自动分组；容差变化/重新扫描后手动组仍保留，只丢弃不存在的成员；组内不再显示「画面不同」徽标且默认按用户决定勾选 — 来源：README「查重的手动分组」、ARCH §4.7/§5.7；验证：Rune headless 测试；旧实现：`ViewModels/DuplicateVideosDialogViewModel.cs`、`Views/DuplicateVideosDialog.xaml(.cs)`（参照 `Tests/DuplicateVideosDialogViewModelTests.cs`）
- [ ] P3-50 **启动/空状态与最近列表**：未打开资源库时中间显示「新建资源库 / 打开资源库」入口；资源库为空时提示导入媒体；工具栏最近打开列表/最近选择；打开失败提示 — 来源：ARCH §4、README「快速开始」；验证：Rune headless 测试；旧实现：`Views/MainWindow.xaml`、`Views/BrowseView.xaml`、`ViewModels/MainViewModel.cs`
- [ ] P3-51 **弹窗尺寸记忆与屏幕适配**：四个可调大小弹窗（导入媒体、移动到、添加标签、查重结果）按 `dialogSizes` 恢复外框尺寸并在显示前用 `WindowSizeRules` 夹到最小尺寸与当前工作区之间（居中按新尺寸计算）；关闭时立即写回并保存，重启沿用；换小屏自动收缩不露出按钮；`TextPromptDialog`/`NewLibraryDialog` 宽度固定高度自适应 — 来源：README「弹窗尺寸记忆」、ARCH §3.5；验证：Rune headless 测试 + 人工回归；旧实现：`Helpers/DialogSizeMemory.cs`、`Helpers/WindowSizeRules.cs`、`Services/DialogService.cs`、`Views/*.xaml`

### 3.10 状态机与 headless 测试

- [ ] P3-52 **交互状态机下沉并单测**：选择/多选锚点、当前显示顺序（批量重命名用）、筛选状态、文件夹展开保持、标签折叠保持、查重手动合并、索引范围、状态栏进度优先级、滚动锚定等状态机迁入 `frameshelf-ui` 并有单元测试 — 来源：PLAN Phase 3；验证：Rust 单元测试 + Rune headless 测试；旧实现：`ViewModels/*.cs`（参照 `legacy/wpf/tests` 对应 ViewModel 测试）
- [ ] P3-53 **关键界面 Rune headless 测试**：元素树断言（key/role/label/文本/选中/勾选）、脚本化点击/键盘/文本输入；至少覆盖启动空状态、打开资源库、三栏布局与分栏、文件夹树筛选/排序、标签管理与选择器、浏览筛选/排序/缩放/多选、详情评分/标签/备注、各弹窗打开与校验、查重窗口分组与手动合并；必要时生成快照 PNG 与组件场景 — 来源：PLAN Phase 3/§6；验证：Rune headless 测试；旧实现：`Views/*.xaml`、`legacy/wpf/tests/FrameShelf.App.Tests` 中交互相关规则测试

---

## Phase 4 — 预览播放与系统集成打磨

### 4.1 libmpv 播放与动图

- [ ] P4-01 **libmpv 初始化配置**：`native_view` 承载应用自建 HWND，初始化前设置 `wid=<hwnd>`、`vo=gpu-next`（或 `gpu`）+ `gpu-api=d3d11`、`hwdec=auto-safe`；关闭 mpv 输入与 OSD（`osc=no`、`osd-level=0`、`input-default-bindings=no`、`input-vo-keyboard=no`、`input-cursor=no` 等）；由 Rune 统一处理键鼠与焦点 — 来源：README「右侧图片大图预览」、ARCH §5.4、PLAN §2.4；验证：人工回归 + 代码审查；旧实现：`Views/PreviewView.xaml(.cs)`（LibVLCSharp `--file-caching=3000` 参考）
- [ ] P4-02 **libmpv 薄封装与属性观察**：每播放器一个 `mpv_handle`（主预览 + 查重窗口各一）；专用线程 `mpv_wait_event`；`mpv_observe_property` 观察 `time-pos`、`duration`、`pause`、`eof-reached`、`core-idle`、`paused-for-cache`、`track-list`、`video-out-params` 等；事件转内部消息更新 `AppState`/`Live`；`END_FILE` 错误映射为界面错误提示；销毁调用 `mpv_terminate_destroy` 回收线程/句柄 — 来源：ARCH §5.4、README「右侧图片大图预览」、PLAN §2.4；验证：集成测试 + 人工回归；旧实现：`ViewModels/PreviewViewModel.cs`（播放计时器/事件语义）
- [ ] P4-03 **播放状态机与资源占用**：选中视频只显封面不加载；点击播放才 `loadfile`；`pause` 不释放占用；`stop` 卸载文件、释放占用、恢复封面；选中切换/资源库切换自动停止；结束/出错释放占用；查重窗口关闭销毁第二 `mpv_handle` 并释放文件句柄（保证随后重命名/回收站成功）；播放控制条始终在视频矩形之外 — 来源：PLAN §2.4、ARCH §5.4；验证：人工回归 + 集成测试（资源释放）；旧实现：`ViewModels/PreviewViewModel.cs`、`Services/MediaPlaybackCoordinator.cs`、`Views/DuplicateVideosDialog.xaml.cs`、`Services/DialogService.cs`
- [ ] P4-04 **倍速、音量、静音**：`speed` 0.5×–2× + `audio-pitch-correction=yes`（scaletempo2）保音调；播放中切换立即生效并持久化 `playbackRate`；`volume` 映射 mpv 0–100 + `volume-max=100` + `mute`；调高音量自动取消静音；播放中调整经事件/定时唤醒刷新 UI（`Live`/`LiveText` 节流）；重新开始播放后重新应用倍速 — 来源：PLAN §2.4、ARCH §5.4；验证：人工回归 + Rune headless 断言；旧实现：`ViewModels/PreviewViewModel.cs`、`Models/PlaybackRates.cs`（参照 `Tests/PreviewPlaybackRateTests.cs`、`Tests/PreviewVolumeTests.cs`）
- [ ] P4-05 **精确 seek 与进度标记跳转**：`seek <秒> absolute+exact`；进度条拖动可 keyframe 预览、释放时精确 seek；标记点击直接精确跳转；点击时播放器未拿到时长则暂存跳转、读到时长后补上；显式进度条拖动/快进退丢弃尚未执行的标记跳转；快进/快退 5 秒步长钳制 0..时长 — 来源：PLAN §2.4、ARCH §5.4；验证：人工回归 + Rune headless 测试；旧实现：`ViewModels/PreviewViewModel.cs`（参照 `Tests/PreviewSeekTests.cs`、`Tests/PreviewMarkerTests.cs`）
- [ ] P4-06 **慢盘播放适配**：mpv `cache=yes` + `demuxer-readahead-secs`/`demuxer-max-bytes`/`cache-secs` 调至约 3 秒预读语义；在机械硬盘上实测并记录起播/拖动延迟；对照旧版 `--file-caching=3000` — 来源：PLAN §2.4/Phase 0/Phase 4、ARCH §5.4:341；验证：人工回归（慢盘实测记录）；旧实现：`ViewModels/PreviewViewModel.cs`（LibVLC 初始化参数）
- [ ] P4-07 **播放占用协调**：`MediaPlaybackCoordinator` 在播放/暂停期间延后同文件的缩略图生成与时长/元数据读取；仅停止、结束、出错或切换视频时释放；缩略图生成在等待锁期间若又开始播放会重新等待 — 来源：PLAN §2.4、ARCH §5.2/§5.3/§5.4；验证：集成测试；旧实现：`Services/MediaPlaybackCoordinator.cs`、`Services/ThumbnailService.cs:161-172`、`Services/VideoDurationReader.cs:42-48`（参照 `Tests/ThumbnailServiceTests.cs`、`Tests/MetadataIndexerTests.cs`）
- [ ] P4-08 **`native_view` 嵌入几何/可见性/焦点/DPI**：视频区域随布局移动缩放、滚动/裁剪正确、多显示器与 100%/150%/200% DPI 正常；视频区域不穿透弹出菜单/下拉框；不抢占 Rune 焦点与快捷键；无黑边/闪烁（必要时记录已知限制与退路） — 来源：PLAN §2.4/风险表、Phase 0 Spike 2；验证：人工回归；旧实现：对照 `Views/PreviewView.xaml(.cs)`（WPF airspace 处理：控件放视频区外）
- [ ] P4-09 **停播/切换/销毁后文件句柄释放**：停止播放、切换选中、关闭资源库/窗口、关闭查重窗口后立即能重命名或移入回收站该文件 — 来源：PLAN §2.4/Phase 4；验证：人工回归 + 集成测试；旧实现：`ViewModels/PreviewViewModel.cs`、`Views/DuplicateVideosDialog.xaml.cs`、`Services/DialogService.cs`
- [ ] P4-10 **动图解码性能与内存优化**：按需加载帧、切换快速释放、每帧切换不重建整棵视图（`poll`/`wake_after` + `Pixels`）；资源上限与旧版一致（300 帧/256 MB/长边 2048，间隔 <20ms→100ms）；大动图不卡顿、长时播放内存稳定 — 来源：PLAN Phase 4/§2.4；验证：人工回归 + 性能记录；旧实现：`Helpers/AnimatedImage.cs`、`Helpers/AnimatedImageLoader.cs`（参照 `Tests/AnimatedImageTests.cs`、`Tests/AnimatedImageLoaderTests.cs`）

### 4.2 系统集成

- [ ] P4-11 **拖放时序与置顶激活**：Drop 事件立即返回让来源窗口拖放调用结束；确有可导入路径且已打开资源库时，在下一轮消息/Dispatcher 将主窗口提到最上层（切换一次 `Topmost` 再激活绕过 Windows 前台锁定），再打开导入窗口；拖入内容已在来源列表；拖放高亮与过滤见 P3-32；无有效路径不置顶不弹窗 — 来源：ARCH §3.4、PLAN §2.4；验证：人工回归（资源管理器真实拖放）；旧实现：`Views/BrowseView.xaml.cs`、`ViewModels/BrowseViewModel.cs`、`Helpers/WindowActivation.cs`
- [ ] P4-12 **默认程序打开**：仅对存在的文件执行系统默认打开（`UseShellExecute` 等价语义）；异常提示用户；未支持/不支持打开的路径不崩溃 — 来源：README「双击使用默认程序打开」、ARCH §5.6；验证：人工回归 + 集成测试；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/MainViewModel.cs`
- [ ] P4-13 **回收站**：使用 `IFileOperation`（`FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI`）或 `SHFileOperationW`；文件/文件夹移入回收站而非永久删除；失败/缺失/占用语义与旧版一致（P2-11、P2-15） — 来源：PLAN §2.4、ARCH §3.6；验证：人工回归 + 集成测试（可注入平台 fake）；旧实现：`Services/LibraryOrganizer.cs`
- [ ] P4-14 **自然排序**：使用系统 `StrCmpLogicalW` 语义；`2月` 在 `10月` 之前；各层树/分组一致 — 来源：PLAN §1.1/§2.4、README「文件夹整理」；验证：Rust 单元测试 + 人工回归；旧实现：`Helpers/NaturalStringComparer.cs`
- [ ] P4-15 **树定位滚动**：`TreeScroll.Center` 语义：已完整可见的节点不动；不可见时滚动到可见/居中；左栏与 MoveTo 弹窗、定位到文件夹、查重定位均复用 — 来源：ARCH §4.8；验证：Rune headless 测试 + 人工回归；旧实现：`Helpers/TreeScroll.cs`、`Views/FolderTreeView.xaml.cs`、`Views/MoveToDialog.xaml.cs`
- [ ] P4-16 **对话框尺寸/居中/工作区夹取**：按 P3-51 实现并复测换小屏、改缩放、多显示器、最大化后还原；尺寸在窗口显示前设置保证居中；关闭立即写回 `dialogSizes` — 来源：ARCH §3.5、README「弹窗尺寸记忆」；验证：Rune headless 测试 + 人工回归；旧实现：`Helpers/DialogSizeMemory.cs`、`Helpers/WindowSizeRules.cs`、`Services/DialogService.cs`
- [ ] P4-17 **焦点、快捷键与中文 IME**：Win32/Rune 按键路由与旧版一致（F2、Delete、Ctrl+M、Ctrl+A、Enter、Space、Esc、方向键规则、`[`/`]`）；滑块/下拉框不抢方向键；倍速下拉框选择后焦点交回预览面板；中文输入法在搜索框、重命名输入、标签输入、评分备注中候选框定位/组合态/Enter/Esc 行为正常 — 来源：PLAN §2.4/Phase 4/风险表、ARCH §5.4；验证：人工回归（真实中文 IME）+ Rune headless 测试；旧实现：`Views/MainWindow.xaml.cs:75-128`、`Views/BrowseView.xaml(.cs)`、`Views/PreviewView.xaml(.cs)`、`Views/TextPromptDialog.xaml.cs`

### 4.3 性能、IO 调度与启动

- [ ] P4-18 **IO 调度与串行化**：数据库单 worker 串行；缩略图生成串行（含 Shell/libmpv）；索引批间隔与一次一文件；播放占用延后；打开资源库不阻塞 UI；列表滚动/重建不触发多余提交或查询；丢失检查分块且每会话一次；文件夹遍历后台；缩略图缓存命中 3 次文件查询在工作线程；卡片行整体替换而非逐项刷新 — 来源：ARCH §7、PLAN Phase 4/门禁 4；验证：集成测试 + 人工回归（机械硬盘）；旧实现：`Services/BackgroundWork.cs`、`Services/SqliteLibraryStore.cs`、`Services/ThumbnailService.cs`、`Services/MetadataIndexer.cs`、`ViewModels/BrowseViewModel.cs`
- [ ] P4-19 **启动与静置性能**：`on_ready` 延迟非可视工作；窗口位置/尺寸按 `on_placement`/旧配置恢复；首帧 CPU-first 可接受；空闲零重绘（`poll` 返回 false）；`Live`/`Tracked`/`Selector`/`memo`/`region` 使用避免整树重建 — 来源：PLAN §2.3/Phase 4；验证：性能基准 + 人工观察；旧实现：语义对照 `Views/MainWindow.xaml.cs:29-56`、`ViewModels/MainViewModel.cs:189-218`
- [ ] P4-20 **大资源库性能不回退**：10k+ 媒体库打开、滚动缩略图网格、切筛选/排序、查重扫描期间界面不卡顿（与旧版对比允许 ±20%，无明显回退）；虚拟化只挂可见行；普通 GPU 与 `CpuFirst::Maybe`（无独显/WARP）环境可用 — 来源：PLAN §1.3 门禁 4、Phase 4/Phase 5；验证：性能基准 + 人工回归；旧实现：`Views/BrowseView.xaml.cs`（虚拟化）、`ViewModels/BrowseViewModel.cs`、`Services/SqliteLibraryStore.cs`
- [ ] P4-21 **Phase 4 退出门禁**：下方「回归重点：历史修复点 / 交互边界」H-01～H-35 逐条回归通过（每条有 headless 测试或人工记录）；机械硬盘 IO 调度复测、启动/静置性能记录归档 — 来源：PLAN Phase 4 退出门禁；验证：Rune headless 测试 + 人工回归；旧实现：见 H 清单

---

## 回归重点：历史修复点 / 交互边界（Phase 4 回归重点）

以下条目全部来自 `docs/ARCHITECTURE.md` 中记录的历史修复点、时序与交互边界，是 Phase 4 的回归重点，**必须逐条有测试或人工回归记录**（可与前文 Phase 1–3 条目互相引用，但验收时单独核对）。

### 导入与拖放

- [ ] H-01 **导入方式不混淆**：三个单选背后三个布尔标志，`SelectedMode` 解析保证互斥（复制与剪切互相清除，避免同时为真静默解析成复制）；导入进行中单选禁用（`CanChooseMode`）；进度与结果文案描述实际执行的 `_ranMode` 而非当前按钮；剪切结果仅在所有文件确实移走（无跳过/失败/留在原位置）时才说明「原文件已从原位置移走」 — 来源：ARCH §3.4；验证：Rune headless 测试；旧实现：`ViewModels/ImportDialogViewModel.cs`（参照 `Tests/ImportDialogViewModelTests.cs`）
- [ ] H-02 **候选文件信息**：导入弹窗候选文件行同时报告数量与总大小（`CandidateText`），剪切/复制前可见体积 — 来源：ARCH §3.4；验证：Rune headless 测试；旧实现：`ViewModels/ImportDialogViewModel.cs`
- [ ] H-03 **Drop 先返回再置顶打开导入窗口**：Drop 时重新读取载荷并立即返回，让来源窗口拖放调用先结束；若确有可导入路径且已打开资源库，再经 Dispatcher 在下一轮消息调用激活（切换一次 `Topmost` 再激活绕过前台锁定），然后打开导入窗口（`initialSources` 已含拖入项）；拖入文件与「添加文件…」一致（单文件来源），拖入文件夹与「添加文件夹…」一致（保留子目录结构）；目标默认当前树选中库内文件夹（汇总节点回根目录）；用户确实导入后刷新树/标签/浏览区并重定索引范围 — 来源：ARCH §3.4；验证：人工回归（资源管理器真实拖放）+ Rune headless 测试；旧实现：`Views/BrowseView.xaml.cs`、`ViewModels/BrowseViewModel.cs`、`Helpers/WindowActivation.cs`、`ViewModels/ImportDialogViewModel.cs`（参照 `Tests/BrowseDropTests.cs`）
- [ ] H-04 **拖放覆盖层/过滤/延迟收起**：`DragEnter` 用 `BrowseDropRules` 过滤并记住结果，`DragOver` 只更新光标与提示不重复访问磁盘；拖动期间覆盖层标注默认目标文件夹与说明；`DropArea` 必须显式透明背景才能成为放置目标；`DragLeave` 后延迟约 150ms 收起提示，此后任意拖动事件取消这次收起（指针在列表与卡片间移动会成对触发 DragLeave/DragEnter；Esc 取消拖动仅收到一次 DragLeave） — 来源：ARCH §3.4；验证：Rune headless 测试 + 人工回归；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseDropRules.cs`

### 文件夹与重命名

- [ ] H-05 **文件夹树点击不跳滚动（`PART_Header` 边界）**：左栏与「移动到…」弹窗共用文件夹树模板，显示文件夹名的那一行必须可被定位为行头（旧版 `PART_Header`），使选中一行时滚动只保证“这一行可见”，已可见行不动；缺少时请求按整个节点（行+全部展开子节点）滚动，节点高于视口时被推到顶部，表现为点一下文件夹列表突然跳一段 — 来源：ARCH §3.5；验证：Rune headless 测试（选中滚动偏移）+ 人工回归；旧实现：`Themes/Theme.xaml`、`Views/FolderTreeView.xaml(.cs)`、`Views/MoveToDialog.xaml`
- [ ] H-06 **顶层手动排序交互边界**：仅资源库根下直接子文件夹可置顶（子文件夹/「全部媒体」/「外部引用」/引用文件夹菜单禁用）；名称/手动切换不影响已记录顺序；切名称再切回手动仍是原顺序；无记录文件夹排在已记录之后并按名称；置顶按当前显示顺序重写整份记录，其余相对顺序不变；正在名称排序时置顶自动切手动；重命名顶层保留位置、删除顶层移除记录、无效记录显示时忽略；切换/置顶只重排顶层节点（节点对象不变、展开与选中保留、不重新查询数据库）；MoveTo 目标树始终名称排序 — 来源：ARCH §3.5；验证：Rune headless 测试 + Rust 单元测试；旧实现：`ViewModels/FolderTreeRules.cs`、`ViewModels/FolderTreeViewModel.cs:108-125`、`ViewModels/MainViewModel.cs:494-630,1810-1887`
- [ ] H-07 **「移动到…」弹窗初始定位**：打开时选中并展开的是文件原来所在文件夹（`SourceFolder`：多选取主选、外部引用不计），与文件夹树当前选中节点无关（在「全部媒体」/搜索结果中移动也从文件所在文件夹开始）；根节点展开；首次渲染后滚动到可见（已可见不动） — 来源：ARCH §3.5；验证：Rune headless 测试；旧实现：`ViewModels/MoveToDialogViewModel.cs`、`Views/MoveToDialog.xaml(.cs)`（参照 `Tests/MoveToDialogViewModelTests.cs`）
- [ ] H-08 **批量重命名边界**：按当前显示顺序（搜索/筛选/随机后也一样）；名称「名称 (1)」「名称 (2)」…不补零；输入以「(数字)」结尾从该数字续编；各文件保留扩展名（图片视频混选互不影响）；占用名称顺延跳过；前面腾出的名称可让给后面且顺序与磁盘改名顺序一致、不覆盖尚未改名文件；动第一个文件前统一校验（长度按各自扩展名），超长/非法整批拒绝不改一半；单文件写库失败改回原名、其余继续、最后列出失败项；被处理记录（含跳过与失败）都推进进度 — 来源：ARCH §3.5；验证：Rust 单元测试 + 集成测试 + Rune headless 测试；旧实现：`Models/BatchRenameRules.cs`、`Services/LibraryOrganizer.cs`（参照 `Tests/BatchRenameRulesTests.cs`、`Tests/LibraryOrganizerTests.cs`）
- [ ] H-09 **名称校验与保留名**：空名称、非法字符 `\ / : * ? " < > |`、Windows 保留名称（如 `CON`）、过长、末尾句点/空格拒绝；文件夹重命名不得含路径分隔符、目标已存在提示“已存在”不自动改名、支持仅改大小写；根目录/外部引用/数据目录不能重命名或创建/删除 — 来源：ARCH §3.5；验证：Rust 单元测试 + 集成测试；旧实现：`Services/LibraryOrganizer.cs:781-809+`、`Models/BatchRenameRules.cs`
- [ ] H-10 **删除文件夹顺序与失败语义**：先删磁盘文件夹再删记录；删磁盘失败（占用等）不改记录；删记录失败条目保留并标为丢失；磁盘上已不存在时跳过磁盘操作只删记录与缩略图且不报错；删除前提示受影响媒体数；外部引用/根目录/数据目录不可删 — 来源：ARCH §3.5；验证：集成测试 + Rune headless 测试；旧实现：`Services/LibraryOrganizer.cs:629-668,762-779`
- [ ] H-11 **外部引用不参与整理/移出边界**：外部引用不参与移动或重命名（单文件直接提示不能修改，批量只计入跳过）；文件/文件夹被手动移动后条目只标丢失仍可移出；库内文件移出只处理磁盘上仍存在的文件，存在但无法删除（占用等）保留条目并提示，引用文件从不触碰磁盘；条目在磁盘已不存在时直接删记录 — 来源：ARCH §3.5/§3.6；验证：集成测试；旧实现：`Services/LibraryOrganizer.cs:671-737`、`Services/SqliteLibraryStore.cs:709-715`
- [ ] H-12 **停播前置与失败回滚**：移动、文件重命名、文件夹重命名前先停止预览播放；磁盘已改名但记录更新失败时把文件或文件夹改回原名；移动目标同名自动重命名，数据库更新失败把文件移回原处 — 来源：ARCH §3.5；验证：集成测试 + 人工回归；旧实现：`Services/LibraryOrganizer.cs`、`ViewModels/MainViewModel.cs`

### 布局、缩放与筛选

- [ ] H-13 **三栏比例模型与旧像素兼容**：三列均为星号列（默认 260/1296、380/1296；中间 = 1 − 左 − 右），上下 6:4；左右最小宽度 140/300，中间 320，上下行最小 90/110/120；拖动改星级权重并换算比例，窗口缩放按比例伸缩，窄于最小宽度时按最小宽度重分配剩余空间不裁右栏；保存星号权重而非渲染宽度；旧像素字段按 `windowWidth − 2×5` 换算一次且不再写回；查重窗口 `duplicatePreviewRatio` 默认 0.3134、拖动关窗写回 — 来源：ARCH §4.1；验证：Rust 单元测试（ColumnRatios/AppSettings）+ Rune headless 测试 + 人工回归；旧实现：`Views/MainWindow.xaml:180-241`、`Views/MainWindow.xaml.cs:47-55,184-252`、`Services/AppSettingsService.cs:266-287`、`Views/DuplicateVideosDialog.xaml:97-99`
- [ ] H-14 **浏览区缩放与滚动**：每行 10..2 默认 5；滑块与 Ctrl+滚轮；不带 Ctrl 滚轮每格固定一行（触控板细分滚动累积到整行）；卡片宽度=中间栏可用宽度÷数量（扣间距）无上限、宽窗口下卡片铺满不右留白；间距固定 12 像素含最后一张、最右列不裁切；缩放只改每行数量与卡片大小，不改筛选/排序/选中且保持滚动不跳顶；`itemsPerRow` 写配置 — 来源：ARCH §4.2；验证：Rune headless 测试 + 人工回归；旧实现：`Views/BrowseView.xaml(.cs)`、`ViewModels/BrowseViewModel.cs:54,1051-1056`、`Models/BrowseZoom.cs`（参照 `Tests/BrowseCardMetricsTests.cs`）
- [ ] H-15 **列表重建滚动锚定**：列表重建（删除、重命名、移动、导入、刷新、后台重新排序）后顶部那一行显式恢复到原位，滚动不动；靠近底部删除/重命名时滚动条不向前跳；后台重排把原顶部条目锚定在顶部；卡片行列表整体替换（一次 Reset）而非逐项 Add — 来源：ARCH §4.2/§7；验证：Rune headless 测试 + 人工回归；旧实现：`Views/BrowseView.xaml.cs`（`ScrollToRowRequested`）、`ViewModels/BrowseViewModel.cs`
- [ ] H-16 **筛选组合与随机排序**：文件夹树、搜索关键字、评分筛选（不限/仅未评分/N 星及以上）、标签筛选（多选默认同时满足可切任一）、排序按 AND 组合；时长排序视频取 `duration_ms`，非视频 0、未读时长按 0、同值按文件名升序；随机排序由工具栏「随机」按钮换种子（再次选择已选中的“随机”不触发），同种子 Fisher–Yates 稳定同序（重命名/改标签/输入搜索词不重排），随机不使用升/降序（降序禁用）；显示当前筛选与结果数量、可一键清除、无匹配提示 — 来源：ARCH §4.3；验证：Rust 单元测试 + 集成测试 + Rune headless 测试；旧实现：`ViewModels/BrowseViewModel.cs`、`Services/SqliteLibraryStore.cs:254-299`、`Models/MediaQuery.cs`（参照 `Tests/BrowseSortTests.cs`）
- [ ] H-17 **时长后台索引交互边界**：只在「时长」排序下读取当前选中库内文件夹（不含子文件夹）的视频；「全部媒体」「外部引用」不读任何文件；切其它排序/汇总节点立即停止并清空进度；在「时长」排序下切文件夹/导入完成/显式刷新继续补齐；读取期间不反复重排，该文件夹视频全部读完后才按时长重排一次（保留选中项、滚动锚定原顶部条目）；进度条与显式命令共用状态栏且命令优先；状态文案「正在读取视频时长 N/M」 — 来源：ARCH §4.3/§4.6/§5.3；验证：Rust 单元测试 + 集成测试 + Rune headless 测试；旧实现：`Services/MetadataIndexer.cs`、`ViewModels/MetadataIndexRules.cs`、`ViewModels/MainViewModel.cs`、`ViewModels/BrowseViewModel.cs`（参照 `Tests/MetadataIndexerTests.cs`）

### 标签与进度标记

- [ ] H-18 **标签管理交互边界**：标签字典只在左下「标签管理」新建；分组只用于整理不影响筛选与媒体标签；分组始终按名称自然排序、组内标签按名称排序；未分组排最后；无任何分组时平铺无标题；折叠状态刷新保留、切换资源库清空；删除分组只置空标签不删标签/关联；标签右键「移到分组 ▸」列其它分组（已归组含“未分组”，不列当前分组）立即移动；新建标签「添加到」默认未分组、选择保留、无分组不显示、新建后自动展开该分组；重名检查不区分大小写（分组允许与标签同名）；删除标签前提示受影响文件数；标签列表显示媒体数量；无标签/未选中提示文案 — 来源：ARCH §4.4；验证：Rune headless 测试；旧实现：`Views/TagManagerView.xaml(.cs)`、`ViewModels/TagManagerViewModel.cs`、`ViewModels/TagGroupRules.cs`
- [ ] H-19 **标签选择框与详情标签块边界**：模态 `TagPickerDialog` 带搜索框；默认隐藏已添加标签、可勾选“显示已添加的标签”；多选时部分已添加标注并可补全；按分组折叠；搜索自动展开所有分组且同时匹配标签名或分组名，只显示有匹配标签的分组；不能随手创建标签；多选详情标签块显示并集、共有正常、部分标注「（部分）」、× 从所有选中项移除 — 来源：ARCH §4.4；验证：Rune headless 测试；旧实现：`ViewModels/TagPickerDialogViewModel.cs`、`Views/TagPickerDialog.xaml(.cs)`、`ViewModels/DetailViewModel.cs`、`Views/DetailView.xaml`（参照 `Tests/TagPickerDialogViewModelTests.cs`）
- [ ] H-20 **进度标记交互边界**：「＋ 添加标记」读取点击时播放进度，之后播放继续不移动标记，取消不添加；播放器未就绪（文件丢失或仍在打开）按钮不可用；备注保存前 trim、>200 字符截断、空备注仅记时间点；圆点与标记块按进度排序，标记块显示时间与备注，过多时在标记条内滚动；点击圆点或标记块跳到对应进度并开始播放，点击时播放器还没时长则暂存、读到时长后补上，显式拖动/快进退丢弃暂存跳转；圆点只有自身大小不影响进度条其他位置点击；文件丢失时标记仍显示但点击只提示视频未就绪；移出媒体/删除文件夹级联删除标记；查重窗口 `MarkerEditingEnabled=false` 隐藏标记条且不读标记表 — 来源：ARCH §4.5/§4.7/§5.4；验证：Rune headless 测试 + 人工回归；旧实现：`ViewModels/PreviewViewModel.cs`、`ViewModels/MediaMarkerViewModel.cs`、`Views/PreviewView.xaml(.cs)`（参照 `Tests/PreviewMarkerTests.cs`、`Tests/MediaMarkerViewModelTests.cs`）

### 长任务进度

- [ ] H-21 **状态栏唯一进度槽**：状态栏左下只有一个进度位置（进度条+文字）紧挨提示文本，所有长任务共用不并排；显式命令（移动「正在移动 3/12」、移出「正在移出 3/12」、删除文件夹「正在删除文件夹（N 项媒体）」、打开/刷新）优先显示；后台时长读取进度被遮住但读取继续，命令结束后回到最新进度、不停半路/不闪空；确定进度开始前报告 `(N,0)`、每处理完一个文件报告一次（跳过/失败也计入 completed，表示走到哪里）；打开/刷新时丢失检查每 48 个一批上报（仅显式打开/刷新传回调，输入搜索/换排序不弹进度）；导入用自身弹窗进度条不占状态栏；删除文件夹/树遍历/查询用不确定进度（主题模板隐藏 `PART_Indicator`、用 `PART_Indeterminate` 循环平移、`ClipToBounds`、切回确定态停动画恢复）；后台进度经同步 `DispatcherProgress` 回 UI，避免迟到报告把已清空进度条重画 — 来源：ARCH §4.6；验证：Rune headless 测试 + Rust 单元测试（进度优先级）+ 人工回归；旧实现：`ViewModels/MainViewModel.cs`（StatusProgress*）、`Helpers/DispatcherProgress.cs`、`Services/LibraryOrganizer.cs`、`ViewModels/BrowseViewModel.cs`、`Themes/Theme.xaml`

### 查重窗口

- [ ] H-22 **查重入口与窗口阶段边界**：仅左栏选中库内文件夹时「查重…」可用（汇总节点不可用）；先采集、后比对：有视频缺时长时先逐个采集（`MeasuringDurations` 显示「正在采集视频时长 N/M」与进度条），采集期间结果区只显示该状态、不显示上一轮或半途结果，比较开始前清空分组；取消采集不比对、窗口只说明已取消；采集完默认比对画面（`ComparingThumbnails`「正在比对画面 N/M」）；容差选择（严格相同/±0.2/±0.5/±1，默认 ±1）立即写 `duplicateToleranceMs`；改变容差只用已有候选重新分组不重新读盘（相似度按新建议保留重算）；改变范围/切换「比对画面」/「重新扫描」才重新扫描；顶部摘要分开计数「疑似重复 N 组（M 个视频）」与「画面不同 K 个」；组标题可折叠、显示锚点时长/容差/成员数/最大差/画面结论；行缩略图进入可视区域才请求（结果列表未虚拟化，`ScrollChanged` 补上）；容差下拉等控件都在左栏、不展开到视频区域上方 — 来源：ARCH §4.7/§5.7；验证：集成测试 + Rune headless 测试 + 人工回归；旧实现：`ViewModels/DuplicateVideosDialogViewModel.cs`、`Services/DuplicateScanService.cs`、`Views/DuplicateVideosDialog.xaml(.cs)`（参照 `Tests/DuplicateVideosDialogViewModelTests.cs`、`Tests/DuplicateScanServiceTests.cs`）
- [ ] H-23 **查重分组/建议保留/默认勾选边界**：锚点聚类（最短为锚、不链式、组≥2、按锚点升序）；每个时长组内按画面再聚类（与锚汉明距离 ≤10 位为同画面；无指纹或画面不同单独成组 `SinglePicture` 标「无重复」、默认不勾选、不参与每组留一个；全组无指纹不拆分）；建议保留 = 文件最大，大小相同库内优先、再最早导入；每行显示与建议保留的相似度（画面 96% 相似/画面未知）；保留项蓝底+左蓝条、待移出红底+左红条、行边框只表示选中（预览细蓝框、多选加粗蓝框）；行缩略图与浏览区共用缓存与限流；顶部说明丢失/读不出时长的跳过数量 — 来源：ARCH §4.7/§5.7；验证：Rust 单元测试 + 集成测试 + Rune headless 测试；旧实现：`ViewModels/DuplicateScanRules.cs`、`Services/ThumbnailFingerprint.cs`、`ViewModels/DuplicateItemViewModel.cs`、`DuplicateGroupViewModel.cs`、`Views/DuplicateVideosDialog.xaml`（参照 `Tests/DuplicateScanRulesTests.cs`、`Tests/DuplicateVideosDialogViewModelTests.cs`）
- [ ] H-24 **查重手动分组边界**：Ctrl/Shift 多选与浏览区一致（Ctrl 切换、Shift 选锚点到点击行一段）；手动组只保存成员 id 与保留项 id；每次重建先把成员从自动组取走（自动组可能降级/消失），再按组内最短时长排序插回自动组之间（落在所选文件最上面一行位置，时长相同手动组排在自动组前）；`KeepId` 不在成员或未指定时按组内最大文件重选；成员 id 不存在丢弃、不足两人消失；合并后默认勾选同组非保留项；「设为保留」改保留项后重新套用分组使勾选交换；「取消合并」删除包含所选行的手动组、成员回自动组；容差变化/重扫后按 id 重套用；组内不显示「画面不同」红色徽标；选择状态 `IsSelected` 与勾选 `IsChecked` 互不影响 — 来源：ARCH §4.7/§5.7；验证：Rust 单元测试 + Rune headless 测试；旧实现：`ViewModels/DuplicateVideosDialogViewModel.cs`（ApplyManualGroups）、`DuplicateGroupViewModel.cs`、`DuplicateItemViewModel.cs`（参照 `Tests/DuplicateVideosDialogViewModelTests.cs`）
- [ ] H-25 **查重窗口预览与生命周期边界**：选中行即切预览；↑/↓ 换行、Space 播放暂停、←/→ 快进退、Esc 关闭；双击行用系统播放器打开；右栏复用主窗口预览组件（第二播放器实例），窗口关闭 `Dispose` 释放避免占用文件导致移出失败；「定位到浏览区」关闭窗口并在浏览区选中该视频（通常只选中与滚动不改筛选）；「移出资源库」勾选项交主窗口确认后走回收站流程，且在窗口关闭、播放器释放后执行 — 来源：ARCH §4.7/§4.8/§5.7；验证：Rune headless 测试 + 人工回归；旧实现：`Views/DuplicateVideosDialog.xaml(.cs)`、`ViewModels/DuplicateVideosDialogViewModel.cs`、`Services/DialogService.cs`

### 定位到文件夹

- [ ] H-26 **定位到文件夹边界**：判断集中在 `RevealRules`（库内相对路径、外部引用绝对路径、根目录文件无节点只显示「资源库根目录」不可点）；跳转只换文件夹，**不清除搜索、评分与标签筛选**；绕过文件夹树选择回调（`SelectFolder(..., notify: false)`），因此必须补一次 `ApplyMetadataIndexingScope()`，否则「时长」排序下后台索引继续读旧文件夹；树收到定位请求后在下一布局回合滚动到可见/居中，已完整可见不动；状态栏说明跳到哪个文件夹、选中哪个文件；查重「定位到浏览区」复用同一路径 — 来源：ARCH §4.8；验证：Rune headless 测试 + 集成测试；旧实现：`ViewModels/RevealRules.cs`、`ViewModels/MainViewModel.cs`（RevealInBrowserAsync）、`Views/FolderTreeView.xaml.cs`、`Helpers/TreeScroll.cs`（参照 `Tests/RevealRulesTests.cs`）

### 播放、焦点与元数据

- [ ] H-27 **播放时方向键/`[`/`]` 焦点归属**：视频画面出现后（`ShowVideoView`），焦点在浏览区或预览区时：←/→ 5 秒快退进（钳制 0 到时长）、↑/↓ 音量 5 步长（0–100，调高自动取消静音）、`[`/`]` 相邻倍速档；进度条与音量条不接收焦点（WPF 历史问题：拖过音量条后左右键变成调音量）；倍速下拉框不取焦点、选完焦点交回预览面板（否则方向键与 `[`/`]` 全部失效）；焦点在其它的下拉框、文本框或浏览区缩放滑块内时方向键仍归这些控件；仅无修饰键生效；非浏览区/预览区上下文不处理 — 来源：ARCH §5.4、`Views/MainWindow.xaml.cs:75-128`；验证：Rune headless 测试 + 人工回归；旧实现：`Views/MainWindow.xaml.cs:75-128`、`Views/PreviewView.xaml(.cs)`、`Views/BrowseView.xaml(.cs)`、`ViewModels/PreviewViewModel.cs`（参照 `Tests/PreviewSeekTests.cs`、`Tests/PreviewVolumeTests.cs`、`Tests/PreviewPlaybackRateTests.cs`）
- [ ] H-28 **播放器其它交互边界**：倍速选择持久化 `playbackRate`、换视频/换资源库不重置、读到不在列表的值取最近一档；旧版 LibVLC rate 只对已打开输入生效，因此选择变化先设一次、`Playing` 事件与 250ms 计时器再补设、播放结束重新开始后重新应用（mpv 对应：确保属性在 loadfile 后仍生效）；音频变速不变调（mpv `audio-pitch-correction=yes`+scaletempo2）；选中视频不创建播放器只显示封面、点击播放才创建；控制条放视频区外；「停止」释放占用、重置到起点并恢复封面、再次播放从头；切换选中自动停止；切换资源库停止；窗口关闭释放播放器；暂停不释放占用，只有停止/结束/出错/切视频释放；旧版本地文件预读缓存 3 秒（mpv 对应 cache/readahead 参数见 P4-06）；动图选中即自动播放、暂停保留位置、继续从暂停处、按文件循环次数播放、播完停最后一帧、切选中/关闭库/关窗停止计时释放全部帧、单帧文件走静态路径 — 来源：ARCH §5.4；验证：Rune headless 测试 + 人工回归；旧实现：`ViewModels/PreviewViewModel.cs`、`Views/PreviewView.xaml(.cs)`、`Helpers/AnimatedImage.cs`、`Helpers/AnimatedImageLoader.cs`（参照 `Tests/PreviewPlaybackRateTests.cs`、`Tests/PreviewSelectionTests.cs`、`Tests/AnimatedImageTests.cs`）
- [ ] H-29 **元数据与索引读取顺序**：详情区只分析当前选中单个文件；后台索引每批 24 条用 id 游标翻页（缺失文件不反复读、不漏后面的记录）；一次只读一个文件且两次间留空隙；播放中读取延后；文件暂时不存在不写行、回来后处理；分析过但无可用信息写全空元数据行作为“已分析过”；索引器与查重共用 `VideoDurationReader.EnsureMetadataAsync`（空行/缺失规则不分叉）；图片 MediaInfo 无宽高时由 Skia 读编码头；进度事件回创建线程，`Stop()` 取消剩余保持待处理，`Dispose()` 释放；系统未装 MediaInfo CLI 不影响（原生库随包） — 来源：ARCH §5.3/§5.4；验证：集成测试；旧实现：`ViewModels/DetailViewModel.cs`、`Services/MetadataIndexer.cs`、`Services/VideoDurationReader.cs`、`Services/MediaInfoMetadataService.cs`（参照 `Tests/MetadataIndexerTests.cs`、`Tests/MediaInfoMetadataServiceTests.cs`）

### IO、缓存与窗口

- [ ] H-30 **线程与 IO 边界**：所有磁盘 IO/复制/libmpv 截帧/MediaInfo 在后台；DB 读写必须离开 UI 线程且经 `BackgroundWork` 串行（旧版 `Microsoft.Data.Sqlite` 异步接口实为同步，直接 await 会卡 UI 线程；机械硬盘上一个磁头服务数据库/媒体/缩略图，并发只增加寻道）；缩略图命中缓存 3 次文件查询在工作线程且访问时间后台写；重排一次性实例化卡片不得在 UI 线程做这些查询；丢失检查会话语义分块；文件夹树遍历 `GetFolders` 后台；导入进度/取消/批量事务；UI 更新回 Dispatcher 且批量添加避免逐项刷新；libmpv 截帧超时并支持取消；Shell 缩略图专用 STA 线程；缩略图管线串行每次一张；打开资源库不阻塞 UI — 来源：ARCH §7；验证：集成测试 + 人工回归（机械硬盘）；旧实现：`Services/BackgroundWork.cs`、`Services/SqliteLibraryStore.cs:1625-1652`、`ViewModels/BrowseViewModel.cs`、`Services/ThumbnailService.cs`、`Services/ThumbnailCache.cs`、`Services/ShellThumbnailGenerator.cs`、`Services/FfmpegThumbnailGenerator.cs`、`Services/LibraryOrganizer.cs`（参照 `Tests/BackgroundWorkTests.cs`、`Tests/ThumbnailServiceTests.cs`）
- [ ] H-31 **缩略图缓存跨会话边界**：访问时间写在缩略图文件本身（命中时更新，同一文件每分钟最多写一次）→ 最久未访问顺序跨会话有效；超上限删最旧直到 ≤ 上限 90%；上限为 0 不限制、负数设置回退默认；只枚举顶层 `.jpg`；删不掉（占用）保留；目录大小内存跟踪，仅清理/首次时枚举；旧版生成的 `<id>.jpg` 可被直接复用（仅按媒体 mtime 与 1 秒容差判新鲜） — 来源：ARCH §5.2；验证：集成测试；旧实现：`Services/ThumbnailCache.cs`、`Services/ThumbnailService.cs:102-108,230,273-300,341-364`（参照 `Tests/ThumbnailCacheTests.cs`）
- [ ] H-32 **窗口与弹窗几何边界**：主窗口宽高夹到 Min 与主屏工作区；保存位置须与虚拟屏幕有交集才使用，否则主工作区居中；最大化保存还原尺寸且下次最大化；四个可调弹窗打开时用 `WindowSizeRules` 把保存尺寸夹到窗口最小尺寸与当前工作区之间（窗口最小尺寸较旧版本可能变化，仍须夹取），尺寸在窗口显示前设好以保证“居中于父窗口”按新尺寸计算；关闭时立刻写回 `dialogSizes` 并保存；`TextPromptDialog` / `NewLibraryDialog` 宽度固定、高度 `SizeToContent` 按内容自适应，说明文字换行/大字体/校验错误时窗口变高、按钮不被下沿裁切；其余四个可调大小弹窗内容区滚动、按钮始终可见 — 来源：ARCH §3.5；验证：Rune headless 测试 + 人工回归（多显示器/缩放）；旧实现：`Views/MainWindow.xaml.cs:151-200,254-266`、`Helpers/DialogSizeMemory.cs`、`Helpers/WindowSizeRules.cs`、`Services/DialogService.cs`、`Views/*.xaml`
- [ ] H-33 **资源库切换与空状态边界**：工具栏是新建/打开/切换入口；切换资源库时文件夹树、标签列表、浏览区整体刷新并停止播放，标签折叠状态清空；尚未打开资源库时中间显示“新建资源库/打开资源库”入口；资源库为空提示导入媒体；`关闭/切换` 时取消挂起任务；打开失败在状态栏/对话框报告不崩溃 — 来源：ARCH §4/§5.4；验证：Rune headless 测试 + 集成测试；旧实现：`ViewModels/MainViewModel.cs`、`ViewModels/BrowseViewModel.cs:282-299`、`ViewModels/FolderTreeViewModel.cs`、`ViewModels/TagManagerViewModel.cs`、`Views/MainWindow.xaml`
- [ ] H-34 **文件夹树共用呈现规则**：左栏资源库文件夹与 MoveTo 目标树使用同一套 `FolderTreeRules`：同一层（含顶层）按名称自然排序、默认折叠（MoveTo 根节点展开）；顶层手动顺序仅作用于主窗口左栏；重命名/新建/删除/移动后展开状态保留、选中上级自动展开；空文件夹显示 — 来源：ARCH §3.5；验证：Rust 单元测试 + Rune headless 测试；旧实现：`ViewModels/FolderTreeRules.cs`、`ViewModels/FolderTreeViewModel.cs`、`ViewModels/MoveToDialogViewModel.cs`（参照 `Tests/FolderTreeViewModelTests.cs`、`Tests/MoveToDialogViewModelTests.cs`）
- [ ] H-35 **评分与评分备注边界**：评分 0–5，0 未评分；评分备注全应用唯一、不属于媒体/资源库；按钮悬停显示备注内容（无备注提示点击添加），点击打开多行输入框；保存去首尾空白、最长 2000 字、留空清除；写 `ratingNote`；已有备注按钮显示小圆点；与评分互不影响；多选评分/标签批量生效 — 来源：ARCH §5.5；验证：Rust 单元测试 + Rune headless 测试；旧实现：`Models/RatingNoteRules.cs`、`ViewModels/DetailViewModel.cs`、`Views/DetailView.xaml(.cs)`、`Views/RatingNoteDialog.xaml(.cs)`（参照 `Tests/RatingNoteRulesTests.cs`、`Tests/AppSettingsServiceTests.cs:78-118`）

---

## Phase 5 — 测试补齐、兼容性验证与发布

### 5.1 测试迁移与 CI

> 说明（2026-12-20）：按维护者要求已删除 GitHub Actions 工作流（`.github/workflows/ci.yml`），CI 验收改为本地/发布前手动执行同等命令与脚本。

- [x] P5-01 **测试迁移率 ≥ 90%**：迁移原 546 个测试中可迁移部分（目标 ≥ 90%）；无法直接迁移的（如依赖 WPF Dispatcher 的测试）用 Rune headless UI 测试 + 手工清单替代，并逐项记录原因 — 来源：PLAN Phase 5/§6、门禁 3；验证：测试统计报告 + 代码审查；旧实现：`legacy/wpf/tests/FrameShelf.App.Tests/*Tests.cs`（47 个测试文件，另有 `TestSupport.cs`、`TestGif.cs` 辅助）。**结果（2026-12-19）**：见 `docs/TEST_MIGRATION.md`，552 个旧版用例中 548 个已迁移/等价覆盖（99.28%），`BackgroundWorkTests` 4 项以 headless/人工回归替代并记录原因
- [x] P5-02 **测试分层齐全**：纯规则 1:1 单元测试；`tempfile` 集成测试覆盖 SQLite schema/迁移/导入/整理/查重/缩略图缓存/时长索引；依赖 Windows API 的测试在 Windows 运行；核心模型可序列化测试 — 来源：PLAN §6；验证：Rust 单元测试 + 集成测试；旧实现：`legacy/wpf/tests/FrameShelf.App.Tests/TestSupport.cs` 等。**结果（2026-12-20）**：`models/` 18 个模型文件均含 `Serialize`/`Deserialize` 派生与 serde 往返测试；分层见 `docs/TEST_MIGRATION.md` §4
- [x] P5-03 **CI 流水线（工作流已按要求删除，保留本地等价检查）**：`rune check`（pin 对齐）、`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`、headless UI 测试；MSVC 构建与打包；发布检查校验许可证材料/版本/DLL 一致 — 来源：PLAN §6/Phase 0/§2.4；验证：本地脚本/命令执行；旧实现：无（新增基础设施）。**结果（2026-12-20）**：已删除 `.github/workflows/ci.yml`；本地保留同等检查命令与 `fetch-libmpv.ps1`、`build.ps1`、`verify-release.ps1`（许可证材料/版本/DLL 哈希检查），并已本地验证打包与校验脚本通过

### 5.2 兼容性验证

- [x] P5-04 **旧版夹具读取验证（最简单兼容）**：用旧版 WPF 生成 `tests/fixtures/legacy-library`（内容按 `tests/fixtures/README.md` §1），新版尝试读取全部字段（schema/版本、媒体路径与文件夹、标签分组、评分、标记、元数据、文件夹顺序、缩略图复用）；读取失败（损坏/不支持的旧格式）时提示用户并丢弃旧数据（`.frameshelf` 改名 `.frameshelf.discarded`），随后按新版格式创建资源库并可正常打开；夹具本体不被测试改写 — 来源：PLAN §1.3 门禁 1、Phase 5、§6；验证：集成测试；旧实现：`Services/LibraryService.cs`、`Services/SqliteLibraryStore.cs`；夹具：`tests/fixtures/legacy-library/`
- [x] P5-05 **旧版 settings.json 直接读取**：读取 `tests/fixtures/legacy-settings.json` 断言字段/默认值/换算/清空旧字段/保存不回写；读取失败（损坏/类型错误）时提示用户、旧文件改名 `.bad` 并改用新版默认设置 — 来源：PLAN §1.3 门禁 2、Phase 5；验证：Rust 单元测试 + 集成测试；旧实现：`Services/AppSettingsService.cs`；夹具：`tests/fixtures/legacy-settings.json`
- [x] P5-06 **缩略图缓存复用**：旧夹具 `.frameshelf/thumbnails/<id>.jpg` 尝试直接复用（新鲜时直接显示，不重复生成）；新实现生成的缩略图命名 `<id>.jpg`、JPEG、≤480 框、原子替换；上限/LRU 行为与旧版一致 — 来源：PLAN §1.3 门禁 1、Phase 5、§2.4；验证：集成测试 + 人工回归；旧实现：`Services/ThumbnailService.cs`、`Services/ThumbnailCache.cs`
- [x] P5-07 **旧库读取/自动补齐迁移**：具备幂等补表/补列能力以读取缺少 `tag_groups`、`tags.group_id`、`media_markers`、`folder_order` 的旧库；读取失败则提示并丢弃旧数据后按新版重建，`schema_version` 保持为 1 — 来源：ARCH §6、README「数据存储」；验证：集成测试；旧实现：`Services/SqliteLibraryStore.cs:160-234`
- [x] P5-08 **版本错误与损坏数据保护**：`formatVersion > 1` / `schema_version > 1` 明确报“由更新版本创建，无法打开”；`< 1` 或非整数报“格式版本不受支持”；损坏 `library.json` 报“资源库标识文件已损坏”；拒绝时不修改库文件/不崩溃 — 来源：PLAN §1.3 门禁 1；验证：集成测试；旧实现：`Services/LibraryService.cs:109-132`、`Services/SqliteLibraryStore.cs:180-193`

### 5.3 UI 自动化与人工回归

- [x] P5-09 **Rune headless 场景覆盖**：启动（含最近资源库/`--library`）、打开资源库、浏览筛选、排序/随机、缩放、批量重命名规则显示顺序、查重分组与手动合并、导入对话框校验与方式文案、快捷键路由、焦点归属（滑块/下拉框/文本框）、标签选择器搜索展开、评分/标签/备注、定位文件夹；元素树断言 + 脚本化点击/键盘/输入 + 必要快照 — 来源：PLAN Phase 5、§6、门禁 3；验证：Rune headless 测试；旧实现：对照 `legacy/wpf/tests/FrameShelf.App.Tests` 中可迁移规则测试。**结果（2026-12-20）**：`phase3_ui` 15 个场景 + `phase4_ui` 7 个场景 + `headless_smoke` 覆盖上述交互；补充 `--library` 两种写法解析单测、批量重命名显示顺序、随机排序换种子、焦点归属（滑块步进/下拉框不抢快捷键）、定位文件夹与标签选择器搜索展开
- [ ] P5-10 **原生人工回归脚本与记录**：资源管理器拖放与置顶时序；文件/文件夹选择对话框；libmpv 实际画面、音频、精确 seek、倍速保调、音量/静音、结束/错误提示；DPI/多显示器（100%/150%/200%）；干净 Windows 10 2004+/Windows 11 x64 运行 `dist/FrameShelf/`；`git pull`/切 tag 重建升级保留用户数据；每项有执行记录与结果 — 来源：PLAN Phase 5/§6；验证：人工回归；旧实现：无（对照旧行为回归）
- [x] P5-11 **中文 IME 人工验证**：搜索框、重命名输入、标签/分组输入、评分备注、文本输入弹窗在真实中文输入法下的候选框定位、组合态、Enter/Esc 行为；若 Rune 不满足，记录问题与兜底方案 — 来源：PLAN §2.4/风险表、README「文件夹整理/重命名/评分备注」、ARCH §3.5；验证：人工回归；旧实现：对照 `Views/TextPromptDialog.xaml.cs`、`Views/BrowseView.xaml`、`Views/DetailView.xaml`。**结果（2026-12-20）**：真实窗口 + 系统中文输入法（Microsoft 拼音）验证通过，记录见 `docs/IME_VERIFICATION.md`：搜索/重命名/新标签/标签分组/评分备注/新建文件夹候选框均正确锚定，组合态 Enter/Esc 与提交后 Enter/Esc 分流符合预期，提交结果已用 SQLite / `settings.json` / 文件系统核对；顺带修复 1320 宽默认窗口下搜索框被工具栏压缩的问题（`browse.rs` 工具栏 flex-wrap + `phase3_ui` 宽度断言）
- [ ] P5-12 **性能基线与对比存档**：脚本生成 10k 媒体记录库，测量打开、筛选、滚动加载、查重耗时与内存，与 WPF 版本对比存档（允许 ±20%，不应明显回退）；测试 `CpuFirst::Maybe` 无独显/WARP 环境可用性；大库不卡顿（门禁 4） — 来源：PLAN §1.3 门禁 4、§6、Phase 5；验证：性能基准 + 人工回归；旧实现：无（与旧版运行数据对比）。**进度（2026-12-20）**：新增 `crates/frameshelf-core/examples/benchmark_10k.rs` 与 `scripts/benchmark-10k.ps1`，已记录 Rust 核心层 10k 库基准（结果见 `docs/PERFORMANCE.md`、`docs/PERFORMANCE_BASELINE_RUST.json`）；WPF 对照与界面层滚动/WARP 实测待补

### 5.4 打包、许可与发布

- [x] P5-13 **一键构建便携目录**：`scripts/build.ps1` 产出 `dist/FrameShelf/`（主程序、`libmpv-2.dll` 及所需 FFmpeg/依赖 DLL、MediaInfo 原生库、`LICENSE`、`licenses/`、`THIRD_PARTY_NOTICES.md`、对应 mpv/FFmpeg 源码包与构建脚本、版本信息）；`scripts/run.ps1` 可运行构建产物；构建脚本原子替换输出目录 — 来源：PLAN §1.3 门禁 6、§2.1、Phase 5；验证：集成测试（脚本冒烟）+ 人工回归（干净环境）；旧实现：无（替换旧 `dotnet publish` 流程图见 `legacy/wpf/README.md:93-107`）。**结果（2026-12-20）**：`scripts/build.ps1` 改为先组装到同卷临时 staging 目录、完备后原子替换 `dist/FrameShelf/`（不完整时退出码 2 并保留旧目录、清理 staging），构建前刷新 `dist/sources/` 并把 `sources/`（mpv / FFmpeg / mpv-winbuild-cmake 源码包、构建脚本、许可证与 `SHA256SUMS`）随包复制；`scripts/package-sources.ps1` 支持复用已校验归档离线刷新并原子替换；`scripts/verify-release.ps1` 新增校验包内 `sources/` 清单（377 项）；新增 `scripts/smoke-package.ps1` 通过 `scripts/run.ps1` 启动隔离夹具资源库并正常关闭（通过）。验证：成功构建替换旧标记文件、强制缺失 libmpv 时旧包保留且无残留 staging、全量 `verify-release.ps1` 通过、`cargo test -p frameshelf-app --test phase3_ui` 15 项通过、`cargo fmt --check` 通过
- [x] P5-14 **第三方预编译 libmpv 的固定与源码归档**：`third_party/versions.lock` 固定提供方、归档与包内文件 SHA-256、mpv / FFmpeg commit 与构建参数；`scripts/fetch-libmpv.ps1` 下载、校验并暂存 `libmpv-2.dll`；`third_party/libmpv-dependencies.md` 列出静态依赖及未固定项；`scripts/package-sources.ps1` 归档对应 commit 的 mpv / FFmpeg 源码与构建脚本 — 来源：PLAN Phase 0/Phase 5/风险表/§2.4；验证：人工回归（哈希复核）+ 发布校验脚本；旧实现：无（新增许可合规要求）。**结果（2026-12-20）**：已实际运行 `package-sources.ps1`，下载并校验 mpv / FFmpeg / mpv-winbuild-cmake 三份归档，生成 `dist/sources/`（含 `SHA256SUMS`、`versions.lock`、构建脚本与许可文本）；`verify-release.ps1` 全量校验通过
- [x] P5-15 **更新路径验证**：拉取新源码/标签后重新执行构建脚本并运行构建产物；用户资源库（`.frameshelf` 在库文件夹内）与 `%LOCALAPPDATA%\FrameShelf\settings.json` 保持不变、继续可用；不依赖 WebView2 等额外运行时 — 来源：PLAN §1.3 门禁 6、§2.1、Phase 5；验证：人工回归；旧实现：对照 `Services/AppSettingsService.cs:136-140`、`Models/Library.cs:32-38`。**结果（2026-12-20）**：用 `scripts/verify-update-path.ps1` 完成隔离两阶段验证（Prepare 旧构建 → `scripts/build.ps1` 重新构建 → Verify 新构建），记录见 `docs/UPDATE_PATH_VERIFICATION.md`：exe 哈希变化确认运行新构建，资源库 17 个文件与 `.frameshelf` 8 个持久文件哈希全部不变，旧库 media/tags/groups/markers/metadata 完整保留，`settings.json` 自定义字段保留，无 `.discarded`/`.bad` 回退、无 WebView2 文件
- [ ] P5-16 **干净环境与分发产物**：`dist/FrameShelf/` 在干净 Windows 10 2004+ / Windows 11 x64 可直接运行；MSVC 运行库依赖已处理（静态 CRT 或随附 VC Runtime）；可提供便携 zip；MSIX/安装器为可选，不作为必需项；视频缩略图兜底已改用随包 libmpv 截帧（不再依赖外部 ffmpeg 或 `ffmpegPath`） — 来源：PLAN §1.3 门禁 6、Phase 5、README「环境要求」；验证：人工回归；旧实现：`Services/FfmpegThumbnailGenerator.cs:41-49`
- [x] P5-17 **许可证合规**：随发布物提供 GPLv2+ 许可证全文、第三方许可声明（`licenses/`、`THIRD_PARTY_NOTICES.md`）、对应版本 mpv/FFmpeg 源码获取方式（源码包或有效书面 offer）与构建脚本；关于页包含 mpv/FFmpeg 等署名与源码获取地址；`LICENSE` 为 GPLv2 全文且源码/README 标注“or later”；确认第三方预编译带来的 GPLv3 组合条款与静态依赖源码提供方式已由维护者认可；发布校验脚本校验版本与随包 DLL 一致 — 来源：PLAN §1.3 门禁 5、§2.4、§6；验证：人工回归 + 发布校验脚本；旧实现：`legacy/wpf/README.md:169-176`（归档说明；Rust 新发布物按 PLAN 补齐）。**进度（2026-12-20）**：`THIRD_PARTY_NOTICES.md` 已回填 skia-safe 0.159.0 / rusqlite 0.44.0 / MediaInfo 26.10.0.0 / windows-rs 0.101.0 / image 0.25.10 / serde / thiserror / libloading 版本与许可；`licenses/` 补充对应许可证原文并更新 `licenses/README.md` 与 SHA-256；`verify-release.ps1` 校验全部许可文件。**收尾（2026-12-20）**：`licenses/rust-dependencies/` 收录 140 个 Rust 第三方 crate 许可证原文与 `manifest.json`（`scripts/update-rust-licenses.ps1` 生成），`licenses/rune/` 补 Rune 第三方声明与字体 OFL 文本；`licenses/libmpv-static/` 收录 87 项静态依赖/102 个许可证/声明文件与 `manifest.json`（含来源 URL/ref 与 SHA-256），`verify-release.ps1` 同时校验两套 manifest 与发布包内文件，现已全量通过。维护者已确认（2026-12-20）按 GPLv3 组合作品条款分发，并确认接受不逐项固定/归档未固定静态依赖源码的现状（保留上游仓库地址与构建日期说明），P5-17 按带说明的残余风险关闭。
- [x] P5-18 **应用图标与版本信息**：主程序图标、版本信息、关于页（含第三方署名/源码地址）、中文界面文案完整 — 来源：PLAN Phase 5；验证：人工回归；旧实现：`legacy/wpf/src/FrameShelf.App/Assets/FrameShelf.ico`、`FrameShelf-icon.png`、`AssemblyInfo.cs`。**结果（2026-12-20）**：新增 `crates/frameshelf-app/assets/FrameShelf.ico`、`app.rc` 与 `build.rs`，通过 Windows SDK `rc.exe` 嵌入图标与版本资源；工具栏新增「关于」按钮，弹窗展示版本、GPL-2.0-or-later 许可证、mpv/FFmpeg 等第三方署名与源码地址；`verify-release.ps1` 校验 exe 版本信息

### 5.5 Dogfood、退出门禁与架构预留

- [ ] P5-19 **Dogfood 与切换**：在副本资源库上 dogfood 一段时间并修复回归，确认后切换默认版本、归档 WPF 代码；本清单 100% 勾选或每个遗留项有明确说明与处置结论（含 P0/P1 遗留为 0） — 来源：PLAN Phase 5/退出门禁、§7 待确认 2 建议标准；验证：人工回归 + 清单核对；旧实现：无
- [x] P5-20 **Phase 6 架构预留（只做预留不实现）**：`frameshelf-core` 不依赖 Windows/Rune 平台 API；平台能力经 trait + 平台 crate 隔离；浏览/预览/查重经 `LibraryBackend`/`MediaSource` 抽象；核心模型与查询/结果结构可 `serde` 序列化；UI 保持响应式布局意识；本期不写网络代码、不引入服务端依赖、不纳入验收 — 来源：PLAN §2.5/§1.2；验证：代码审查 + 集成测试（无平台依赖检查）；旧实现：无（新架构约束）。**结果（2026-12-20）**：`traits.rs` 新增 `MediaLocation`（本地/远程可序列化）与 `MediaSource`/`LocalMediaSource` 抽象；新增 `crates/frameshelf-core/tests/architecture_boundaries.rs` 检查核心 Cargo.toml/源码不引入 Windows/Rune/网络依赖，并验证媒体源解析与序列化往返
