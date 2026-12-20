# 测试迁移报告（Phase 5 / P5-01）

本文记录 `legacy/wpf/tests/FrameShelf.App.Tests` 到 Rust + Rune 实现测试的迁移映射与结果，对应
`docs/REWRITE_CHECKLIST.md` 的 P5-01（测试迁移率 ≥ 90%）。统计日期：2026-12-19。

## 1. 统计口径与结论

- 旧版测试文件：47 个（另有 `TestGif.cs`、`TestSupport.cs` 两个辅助文件，不含测试用例）。
- 旧版用例数：**552**（`[Fact]` 408 + `[Theory]` 的 `[InlineData]` 144）。
  > 旧文档/README 中的“546 个测试”是早期基线；按当前归档源码重新扫描为 552，
  > 以下以更保守的 552 作为分母。
- 已迁移或已有等价覆盖：**548**。
- 无法直接迁移、以替代方式覆盖：**4**（`BackgroundWorkTests.cs`）。
- 直接迁移率：**548 / 552 = 99.28%**，满足 ≥ 90% 的目标。
- 新实现测试总数：**670**（`cargo test --workspace -- --list`，另有 1 个 ignored doctest）：
  - `frameshelf-core` 单元测试 585
  - `frameshelf-media` 单元测试 31
  - `frameshelf-platform-win` 单元测试 23
  - `frameshelf-ui` 单元测试 8
  - 集成/无头测试 23（`headless_smoke` 1、`phase2_real_flow` 1、`phase3_ui` 11、`phase4_ui` 7、
    `legacy_library_compat` 3、`phase2_flow` 1）

## 2. 逐文件迁移映射

| 旧版测试文件 | 用例数 | 新实现目标 | 方式 | 说明 / 未迁移原因 |
| --- | ---: | --- | --- | --- |
| `AnimatedImageLoaderTests.cs` | 15 | `frameshelf-media::image`、`frameshelf-ui` 动图播放测试 | 合并迁移 | 解码/合成/帧数上限/时长归一/取消；GIF 合成场景由 `image` 与 `phase4_ui` 覆盖 |
| `AnimatedImageTests.cs` | 23 | `frameshelf-media::image`、`phase4_ui::animated_image_playback_pause_resume_and_release` | 合并迁移 | 循环、有限轮次、负时间与空帧归一 |
| `AppSettingsServiceTests.cs` | 24 | `models::app_settings`、`services::settings`、`legacy_library_compat` 设置夹具 | 直接迁移 | 含 `legacy-settings.json` 读取/换算/不回写旧宽度字段 |
| `BackgroundWorkTests.cs` | 4 | Rune 运行时异步任务（无 WPF Dispatcher） | 替代验证 | WPF `Dispatcher` 单线程队列语义不直接迁移；由 `phase2_real_flow`、`phase3_ui`、`phase4_ui` 的无头异步/延迟流程与人工回归清单覆盖 |
| `BatchRenameRulesTests.cs` | 23 | `rules::batch_rename`、`services::organizer` 批量重命名测试 | 直接迁移 | 起始编号、跳过占用、保留扩展名、大小写不敏感 |
| `BrowseCardMetricsTests.cs` | 6 | `frameshelf-ui::layout::card_metrics_*`、`zoom_anchor_*` | 合并迁移 | 卡片宽度、最小宽度、缩放锚点 |
| `BrowseDropTests.cs` | 5 | `rules::browse_drop`、`phase3_ui::drag_drop_*` | 直接迁移 | 拖入过滤、去重、默认目标提示 |
| `BrowseFolderFilterTests.cs` | 1 | `rules::folder_tree`、`phase2_flow`、`phase3_ui::open_library_*` | 直接迁移 | 仅显示所选文件夹直接媒体 |
| `BrowseMissingProgressTests.cs` | 1 | `services::organizer::find_missing_media_*`、`phase2_flow` | 直接迁移 | 丢失文件检查上报进度 |
| `BrowseRenameKeyTests.cs` | 1 | `phase3_ui::rename_bar_and_remove_confirmation_work` | headless 迁移 | F2 打开重命名栏 |
| `BrowseSortTests.cs` | 9 | `store::*` 排序测试、`services::duplicate_scan` 时长排序、`phase3_ui`/`phase4_ui` 排序交互 | 合并迁移 | 时长排序、随机种子、滚动位置保持 |
| `BrowseZoomTests.cs` | 2 | `rules::browse_zoom`、`layout::zoom_anchor_*` | 直接迁移 | 每行 2–10 格及滑块范围 |
| `ColumnRatiosTests.cs` | 11 | `rules::column_ratios`、`layout::columns_preserve_ratios_and_min_widths` | 直接迁移 | 默认比例、最小宽度、缩放归一 |
| `DuplicateScanRulesTests.cs` | 16 | `rules::duplicate_scan` | 直接迁移 | 时长容差聚类、画面分组、建议保留 |
| `DuplicateScanServiceTests.cs` | 8 | `services::duplicate_scan` | 直接迁移 | 时长补齐、缩略图指纹、取消与选项开关 |
| `DuplicateVideosDialogViewModelTests.cs` | 24 | `rules::duplicate_scan`、`services::duplicate_scan`、`phase3_ui::duplicate_window_*`、`phase4_ui::duplicate_window_second_player_*` | headless 迁移 | 分组/手动合并/容差/预览/第二播放器生命周期 |
| `FolderTreeViewModelTests.cs` | 17 | `rules::folder_tree`、`phase2_flow`、`phase3_ui` 文件夹交互 | headless 迁移 | 自然排序、折叠状态、置顶、手动顺序、定位滚动 |
| `ImportDialogViewModelTests.cs` | 13 | `services::import`、`rules::browse_drop`、`phase3_ui::import_new_folder_*` | headless 迁移 | 来源列表、导入方式提示与确认文案 |
| `ImportServiceTests.cs` | 18 | `services::import` | 直接迁移 | 复制/移动/引用、重名冲突、取消、进度、跳过 |
| `LibraryOrganizerTests.cs` | 79 | `services::organizer` | 直接迁移 | 移动/重命名/批量重命名/删除/文件夹整理/回滚 |
| `LibraryServiceTests.cs` | 9 | `services::library`、`legacy_library_compat` | 直接迁移 | 创建/打开/损坏/版本拒绝/初始化 |
| `MediaFormatsTests.cs` | 9 | `rules::media_formats`、`models::media_kind` | 直接迁移 | 图片/视频/动图扩展名分类 |
| `MediaInfoMetadataServiceTests.cs` | 5 | `frameshelf-media::mediainfo`、`services::metadata` | 直接迁移 | 图片宽高、视频属性、缺失/非媒体、取消 |
| `MediaMarkerStoreTests.cs` | 8 | `store::tests::marker_tests` | 直接迁移 | 标记排序、备注裁剪、删除级联、越界拒绝 |
| `MediaMarkerViewModelTests.cs` | 9 | `store` 标记测试、`phase3_ui`/`phase4_ui` 预览标记交互 | headless 迁移 | 时间文本、进度条位置、备注更新 |
| `MetadataIndexerTests.cs` | 10 | `services::metadata_indexer` | 直接迁移 | 范围切换、待处理保留、播放占用等待、停止 |
| `MetadataIndexRulesTests.cs` | 11 | `rules::metadata_index` | 直接迁移 | 哪些排序/节点触发时长索引 |
| `MoveToDialogViewModelTests.cs` | 11 | `rules::folder_tree`、`phase2_flow`、`phase3_ui` 移动到交互 | headless 迁移 | 初始选中、树展开、来源文件夹、确认结果 |
| `NullServiceTests.cs` | 2 | `services::null` | 直接迁移 | 空缩略图/元数据服务 |
| `PlaybackRateTests.cs` | 20 | `rules::playback_rates`、`phase4_ui::video_preview_state_machine_*` | 直接迁移 | 档位、吸附、标签 |
| `PreviewMarkerTests.cs` | 9 | `store` 标记测试、`phase4_ui::video_preview_state_machine_speed_volume_and_markers` | headless 迁移 | 加载/新增/编辑/删除/跳转 |
| `PreviewPlaybackRateTests.cs` | 10 | `rules::playback_rates`、`phase4_ui` 播放状态机 | headless 迁移 | 档位切换、保存与恢复 |
| `PreviewSeekTests.cs` | 9 | `phase4_ui` 播放状态机、`frameshelf-media::mpv` 集成测试 | headless 迁移 | 5 秒跳转、边界夹取 |
| `PreviewSelectionTests.cs` | 3 | `phase4_ui::switching_selection_stops_playback_and_releases_lease`、`phase3_ui` 预览交互 | headless 迁移 | 选中不自动播放、缓存参数、停止重置 |
| `PreviewShowTests.cs` | 3 | `phase3_ui`/`phase4_ui` 视图中视频预览 | headless 迁移 | 同媒体重用、换文件/库、空状态 |
| `PreviewVolumeTests.cs` | 4 | `phase4_ui::video_preview_state_machine_speed_volume_and_markers` | headless 迁移 | 音量步进、夹取、静音交互 |
| `RatingNoteRulesTests.cs` | 4 | `rules::rating_note` | 直接迁移 | 去空白、保留换行、截断、空备注 |
| `RevealRulesTests.cs` | 4 | `rules::reveal` | 直接迁移 | 子文件夹定位、根目录不可定位、外部引用 |
| `SqliteLibraryStoreDurationQueryTests.cs` | 3 | `store::tests::duration_tests` | 直接迁移 | 时长/分辨率查询、空元数据、子文件夹范围 |
| `SqliteLibraryStoreTests.cs` | 36 | `store::tests::store_tests`、`store::tests::migration_tests`、`legacy_library_compat` | 直接迁移 | schema、查询/筛选/排序、重命名、标签、标记、元数据、folder_order、旧库迁移 |
| `TagGroupRulesTests.cs` | 11 | `rules::tag_group` | 直接迁移 | 分组排序、未分组、折叠、移动目标 |
| `TagPickerDialogViewModelTests.cs` | 18 | `rules::tag_group`、`phase3_ui::rating_tag_picker_and_rating_note_flow` | headless 迁移 | 已分配标签、搜索、分组展开、确认计数 |
| `ThumbnailCacheTests.cs` | 9 | `services::thumbnails` 缓存相关测试 | 直接迁移 | LRU、访问时间、跟踪写入、无上限 |
| `ThumbnailFingerprintTests.cs` | 6 | `rules::thumbnail_fingerprint`、`frameshelf-media::fingerprint` | 直接迁移 | dHash、相似度、无结构帧、未知图片 |
| `ThumbnailGeneratorTests.cs` | 4 | `frameshelf-media::image`、`frameshelf-media::mpv_thumbnail`、`frameshelf-platform-win::shell_thumbnails` | 直接迁移 | 图片/视频缩略图生成与失败返回 |
| `ThumbnailServiceTests.cs` | 13 | `services::thumbnails`、`legacy_library_compat::legacy_fixture_thumbnail_cache_is_reused_without_generating` | 直接迁移 | 新鲜命中、过期重建、原子替换、并发合并、播放占用延后、旧版缓存复用 |
| `WindowSizeRulesTests.cs` | 12 | `rules::window_size`、`frameshelf-ui::layout::dialog_clamp_*` | 直接迁移 | 尺寸校验、夹取、最小/最大值、默认值 |

## 3. 未直接迁移项与替代验证

| 旧版用例 | 未迁移原因 | 替代验证 |
| --- | --- | --- |
| `BackgroundWorkTests` 4 项：`RunsTheOperationOffTheCallingThread`、`RunsOneOperationAtATime`、`CancellationIsObservedBeforeTheWorkStarts`、`FailuresReachTheCallerAndTheQueueKeepsWorking` | 旧版直接测试 WPF `Dispatcher`/`BackgroundWork` 队列细节；Rust 版无线程绑定的 Dispatcher，改为 Rune 状态机与同步服务内部串行化，同一抽象不再存在 | `phase2_real_flow`、`phase3_ui`、`phase4_ui` 的异步/下一轮更新流程；`frameshelf-core` 中所有带取消令牌的服务测试；原生人工回归清单中的文件操作与播放占用时序 |

## 4. 测试分层现状（P5-02）

- 纯规则 1:1 单元测试：`rules::*`、`models::*`、`frameshelf-ui::layout`、`frameshelf-media::image/fingerprint`。
- 集成测试（`tempfile`）：`services::*`、`store::tests`、`phase2_flow`、`legacy_library_compat`。
- Windows API 测试：`frameshelf-platform-win`（回收站、Shell 缩略图、默认程序/定位、单实例、窗口信息）。
- Rune headless UI：`crates/frameshelf-app/tests/phase3_ui.rs`、`phase4_ui.rs`、`headless_smoke.rs`。
- 兼容性夹具：`tests/fixtures/legacy-library`、`legacy-library-manual`、`legacy-settings.json`，测试只读夹具本体。

## 5. 复核命令

```powershell
# 旧版用例统计（Fact 408 + InlineData 144 = 552）
Get-ChildItem legacy/wpf/tests/FrameShelf.App.Tests -Filter *.cs |
  Where-Object { $_.Name -notin @('TestGif.cs','TestSupport.cs') } |
  ForEach-Object {
    $text = Get-Content $_.FullName -Raw
    [pscustomobject]@{
      File = $_.Name
      Cases = ([regex]::Matches($text, '\[Fact\]')).Count + ([regex]::Matches($text, '\[InlineData')).Count
    }
  } | Measure-Object Cases -Sum

# 新实现测试清单（670 项 + 1 ignored doctest）
cargo test --workspace -- --list
```
