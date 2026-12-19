# AppState 与组件边界设计（初稿）

> 阶段：Phase 0 产出初稿，供 Phase 1–3 实现者直接落地。
> 依据：`docs/RUST_REWRITE_PLAN.md`（§2.2 仓库结构、§2.3 职责与状态边界、§2.4 关键技术方案、§2.5 跨平台约束）、`docs/RUNE_API_NOTES.md`（固定 revision `60cc4d6173295bc40ed772d48fe60587ee4b1669` 上已核实的 Rune API）、`docs/DATA_COMPATIBILITY.md`（settings / schema / 路径契约）、`docs/spikes/*.md`（rune-ui / mpv-native-view / drag-drop / image-preview / shell-thumbnail / mediainfo-ffi / recycle-bin），以及归档的 WPF 实现 `legacy/wpf/src/FrameShelf.App/`。
> 约定：文中 `App/` 指 `legacy/wpf/src/FrameShelf.App/`；旧实现的行为以源码与 `docs/ARCHITECTURE.md` 为准，二者有差异的地方标注「待确认」。当前 `crates/frameshelf-ui/src/app_state.rs` 仍是 Phase 0 的最小占位（仅 `active_pane`），本文描述的是 Phase 1–3 的目标形态。

---

## 0. 总体原则

1. **单进程、单份 `AppState`**：主窗口与查重窗口（第二个 OS 窗口）通过 `App::shared_window` / `Tx::open_shared_window` 共享同一个 `AppState`；视图函数只读 `&AppState`，所有事件处理器直接 `&mut AppState`，不引入命令清单、事件总线或 IPC 序列化（计划 §2.3）。
2. **UI 状态与业务能力分层**：`frameshelf-core` 只含模型、纯规则、SQLite 存储和服务（不依赖 Rune / Windows）；`frameshelf-ui` 持有全部界面状态与视图；`frameshelf-media`、`frameshelf-platform-win` 封装原生能力。`frameshelf-ui` 通过 core 的 trait 调用服务，不直接拼 SQL、不直接调用 `windows` crate。
3. **状态按更新频率与失效范围分类**：
   - 普通字段：筛选条件、选择、列表、对话框、进度等低频值；
   - `Live<T>` / `LiveText`：播放进度、时间文本、音量、图片缩放/平移等连续值，不触发整棵视图重建；
   - `Tracked<T>` / `region` / `memo`：把大块派生视图或缩略图卡片的重建限制在局部；
   - 后台任务私有：SQLite 连接与游标、缩略图生成队列、MediaInfo 句柄、mpv 核心句柄与事件线程、查重/导入任务的中间状态，不进 `AppState`；
   - 共享服务（`Arc`）：SQLite 工作线程句柄、缩略图服务、`MediaPlaybackCoordinator`、mpv 工厂/动态库等长生命周期对象，由 `frameshelf-app` 组合根创建并传给 `AppState`。
4. **所有磁盘 IO 离开 UI 线程**：数据库、文件枚举、缩略图生成、MediaInfo、ffmpeg、查重、导入、回收站都在后台执行；UI 线程只做状态更新和 Rune 布局/渲染（`docs/ARCHITECTURE.md` §7、`BackgroundWork.cs` 注释、计划 §2.4）。
5. **文件操作前先停止播放**：重命名、移动、移出、删除文件夹、关闭查重窗口都必须先确保预览不再占用目标文件（旧版 `MainViewModel.cs` 在四类操作前调用 `Preview.Stop()`，查重窗口在 `finally` 中 `viewModel.Dispose()` 后才处理移出结果；mpv spike 实测 `stop` 后文件可独占打开/重命名）。

---

## 1. AppState 结构

### 1.0 顶层形状

`AppState` 建议由一个顶层结构体加若干职责子结构体组成（`frameshelf-ui/src/app_state.rs`，子状态实现可拆到同目录模块）。下面只是形状示意，字段含义与来源见 1.1–1.12：

```rust
pub struct AppState {
    pub runtime: RuntimeMeta,          // 运行期句柄：Waker、WindowHandle、共享服务 Arc
    pub settings: AppSettings,         // 与 settings.json 20 个字段一一对应（core 模型）
    pub layout: LayoutState,           // 主窗口几何/比例、弹窗尺寸的视图侧状态

    pub library: LibrarySessionState,  // 资源库生命周期、全局忙碌/状态栏文本、最近资源库
    pub folder_tree: FolderTreeState,  // 文件夹树
    pub catalog: CatalogState,         // 资源库标签字典（标签/分组）与当前选中项在库内的别名
    pub browse: BrowseState,           // 查询条件、结果条目、选择、滚动/缩放
    pub detail: DetailState,           // 详情面板（主选中项的文件信息/元数据/评分/标签块/备注）
    pub tag_manager: TagManagerState,  // 左下标签管理
    pub preview: PreviewState,         // 主预览/播放（含一个 MpvSlot）

    pub dialog: DialogState,           // 当前模态弹窗（枚举或独立 Option 槽）
    pub message: Option<MessageState>, // 确认/错误消息框（可叠加在其它弹窗之上）
    pub duplicate: Option<DuplicateWindowState>, // 查重窗口（共享同一 AppState 的第二窗口）
    pub progress: ProgressState,       // 状态栏长任务进度（显式命令 + 后台时长索引）
    pub thumbnails: ThumbCache,        // 缩略图显示缓存（Pixels + LRU + token 表）
    pub deferred: DeferredState,       // 拖放等延迟轮次（due_at / wake key）
    pub pending_file_ops: PendingFileOp, // 可选：等待播放器释放后再执行的文件操作（见 §4.6）
}
```

> 说明：`RuntimeMeta` 中的 `Waker`、`WindowHandle`、`NativeView` 槽、`Pixels` 等属于 Rune/平台句柄，不参与序列化，但放在 `AppState` 中可以保证跨视图重建保持身份（尤其 `NativeView` 槽和 `TextEdit`）。纯数据子结构（如 `BrowseState` 的查询与条目）应能脱离 Rune 构造和单元测试。

### 1.1 资源库生命周期与全局界面（来源：`MainViewModel.cs`、`AppSettings.cs`）

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `library.session` | `Option<LibrarySession>`：`library: Library`、`store: Arc<dyn LibraryBackend>`（本地为 SQLite worker 句柄）、`token: CancelToken`、`generation: u64` | `MainViewModel._currentLibrary`、`_store`、`_storeGeneration`、`_libraryToken`、`_libraryCancellation`（`MainViewModel.cs:30-41`） | 一次只打开一个资源库；切换/关闭时取消旧 token、递增 generation、清空各子面板 |
| `library.has_library` | `bool` | `MainViewModel.HasLibrary` | 未打开时显示空状态入口；控制导入/刷新/文件夹/整理/查重等命令可用性 |
| `library.is_busy` | `bool` | `MainViewModel.IsBusy` | 显式整理命令（新建/打开/重命名/移动/移出/删除文件夹/刷新）互斥；忙碌时禁止重入与刷新、拖放导入给出提示 |
| `library.status_text` | `String`（普通） | `MainViewModel.StatusText` | 状态栏左侧提示文本；错误不在这里弹窗，而是配合 `message` 槽 |
| `library.display_name` / `window_title` | `String` | `LibraryDisplayName`、`WindowTitle` | 未打开时为“未打开资源库”/“FrameShelf”；打开后 `FrameShelf — {name}`（可用 `Tx::set_title`） |
| `library.total_media_count` | `usize` | `MainViewModel.TotalMediaCount` | 供文件夹树「全部媒体」计数与 `is_library_empty` 推导 |
| `library.import_status_text` | `String` | `MainViewModel.ImportStatusText` | 导入弹窗打开期间在状态栏同步的“导入 3/12”文本，关闭后清空 |
| `library.metadata_index` | `MetadataIndexUi { scope: Option<(MediaLocationKind, String)>, text: String, percent: f64 }` | `MainViewModel._metadataScope`、`MetadataIndexText`、`MetadataIndexPercent`（`MainViewModel.cs:37,152-160,1523-1667`） | 低优先级进度来源；仅在按时长排序且选中真实文件夹时存在；进度事件只在 scope 仍匹配且仍是时长排序时接受 |
| `library.operation_progress` | `Option<StatusProgress { text: String, percent: f64, is_indeterminate: bool }>` | `MainViewModel._operationProgress`（`MainViewModel.cs:146-175,1669-1715`） | 显式命令进度，优先于 `metadata_index` 显示；结束时清空并让后台时长进度重新显露 |
| `library.recent_libraries` | `Vec<RecentLibrary>`（或直接从 `settings.recent_libraries` 读取） | `MainViewModel.RecentLibraries`、`HasRecentLibraries`、`RefreshRecentLibraries` | 最多 10 项；打开资源库后置顶并保存；打开最近项时若目录不存在则报错并移除该项 |
| `library.is_restoring_folder_order` | `bool` | `MainViewModel._isRestoringFolderOrder` | 恢复手动顺序期间禁止把空状态写回数据库 |
| `library.pending_file_op` | `Option<PendingFileOp>` | 旧版 `Preview.Stop()` 同步调用隐含语义（见 §4.6） | 可选：若播放器卸载文件需要等待确认，记录“停止完成后要执行的重命名/移动/移出/删除文件夹/查重返回动作” |

**不进 `AppState` 的资源库数据**：`_metadataIndexer` 实例及游标、`_storeGeneration` 旧值、旧 `CancellationTokenSource`、`_services` 集合（改为 `RuntimeMeta` 的共享服务引用）。这些由后台任务或 `RuntimeMeta` 持有。

### 1.2 文件夹树（来源：`FolderTreeViewModel.cs`、`FolderNodeViewModel.cs`、`FolderOrderState.cs`、`FolderTreeRules.cs`）

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `folder_tree.roots` | `Vec<FolderNode>`；`FolderNode { key: FolderKey, label: String, location_kind: Option<MediaLocationKind>, folder: Option<String>, count: i32, is_root: bool, children: Vec<FolderNode> }` | `FolderTreeViewModel.Roots`、`FolderNodeViewModel` | 顶层固定首节点「全部媒体」（`location_kind=None, folder=None`）、末尾「外部引用」（`location_kind=Some(Referenced), folder=None`）；库内文件夹来自 `GetFolders` + 磁盘物理目录（空文件夹计数 0），`recursive_count` 由子节点实时求和（或派生函数） |
| `folder_tree.selected` | `Option<FolderKey>`（或 `(Option<MediaLocationKind>, Option<String>)`） | `FolderTreeViewModel.SelectedNode`、`SelectedKind`、`SelectedFolder` | 选中文件夹只显示直接包含的媒体（`IncludeSubfolders=false`）；外部引用节点按绝对目录层级展示 |
| `folder_tree.expanded` | `HashSet<FolderKey>` | `Load()` 内从 `IsExpanded` 收集（`FolderTreeViewModel.cs:164-167,204-210`） | 刷新后保留展开状态；默认折叠；选中节点及被选路径自动展开；切换资源库清空 |
| `folder_tree.sort_mode` | `FolderSortMode::{Name, Manual}` | `FolderTreeViewModel.SelectedSortOption` / `SortMode` | 仅影响顶层库内文件夹；子文件夹、外部引用、全部媒体始终按名称自然排序 |
| `folder_tree.manual_order` | `Vec<String>`（顶层相对路径，最前为最上） | `FolderTreeViewModel.ManualOrder` | 从 `GetFolderOrder` 读入，切换名称排序时仍保留；`PinToTop` 按当前显示顺序重写整份记录并切到手动排序；重命名保留位置、删除移除记录 |
| `folder_tree.has_folders` | `bool` | `FolderTreeViewModel.HasFolders` | 未打开资源库为 false |
| `folder_tree.reveal_request` | `Option<FolderKey>`（一次性） | `FolderTreeViewModel.RevealRequested` 事件 | 仅在“定位到文件夹”（详情/查重窗口）时设置；树视图消费后按“只滚到可见（居中），已完整可见不动”执行（`TreeScroll.Center` 语义） |
| `folder_tree.node_order`（派生） | 视图/规则计算 | `FolderTreeRules.SortAllChildren` / `OrderTopLevel` | 自然排序需要 `NaturalSort` trait（Windows 实现为 `StrCmpLogicalW`） |

**规则下沉**：`FolderTreeRules`（自然排序比较器注入、`PinFirst`、`RenameInOrder`、`RemoveFromOrder`、`ExpandAncestors`、`IsTopLevelLibraryFolder`）全部放 `frameshelf-core::rules::folder_tree`；`FolderNodeViewModel` 的 `IsExpanded/IsSelected` 不进入实体模型，展开/选中集合由 `FolderTreeState` 单独维护。写入 `folder_order` / `folder_sort_mode` 经 `LibraryBackend`，切换排序或置顶时由 UI 调状态方法并保存（`_isRestoringFolderOrder` 保护）。

### 1.3 浏览查询与结果（来源：`BrowseViewModel.cs`、`MediaItemViewModel.cs`、`MediaQuery.cs`、`BrowseOptions.cs`、`BrowseZoom.cs`）

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `browse.search_edit` | `TextEdit`（Rune 受控输入模型） | `BrowseViewModel.SearchText` + XAML 搜索框 | 文本变化时走 300 ms 防抖（`SearchDebounceMilliseconds=300`）；查询用 `text.trim()`，空白视为无搜索；I/O 使用 spike 2.4 的 `on_edit`/`on_input_change` 模式 |
| `browse.sort_field` | `MediaSortField`（FileName/Size/Duration/LastWriteTime/Rating/ImportedAt/Random） | `SelectedSort`（`SortOption`） | 选项标签表放 UI 常量；排序枚举在 core `MediaQuery` |
| `browse.sort_descending` | `bool` | `IsDescending` | 随机排序时禁用（`is_random_sort` 派生） |
| `browse.rating_filter` | `RatingFilter`（不限 0 / 未评分 -1 / N 星及以上 1..5） | `SelectedRating`（`RatingFilterOption`） | 映射到 `MediaQuery.UnratedOnly` / `MinRating` |
| `browse.tag_match` | `TagMatchMode::{All, Any}` | `SelectedTagMatch` | 默认 All |
| `browse.checked_filter_tag_ids` | `HashSet<i64>` | `FilterTags[].IsChecked` | 标签字典刷新时保留仍存在的已勾选 id；删除标签则从结果移除并触发重载 |
| `browse.folder_filter` | `Option<(MediaLocationKind, String)>`（None = 全部媒体） | `_folderKind`、`_folder`、`SetFolderFilter` | 由文件夹树选择回调或“定位到文件夹”设置；`ClearFilters` 清空并触发 `FolderResetRequested` 语义（树选根、重算时长索引范围） |
| `browse.random_seed` | `i32` | `_randomSeed`（`BrowseViewModel.cs:41`） | 选择随机排序或点「随机」按钮时换一个与当前不同的种子；同一 seed 保证重命名/改标签/输入搜索词不重新洗牌 |
| `browse.items` | `Vec<MediaItem>`；条目含 `record: MediaRecord`、`tags: Vec<Tag>`（或 tag id 集）、`rating: i32`、`is_selected: bool`、`is_missing: bool`、`metadata: Option<MediaMetadata>`（按需加载） | `BrowseViewModel.Items`、`MediaItemViewModel` | 列表整体替换（不逐项 push）；条目身份按记录 id 保留选中/主选中；`Rows` 不再存储在状态里，由 `views::browse` 用 `items_per_row` 派生虚拟行 |
| `browse.result_count` / `is_loading` | `usize` / `bool` | `ResultCount`、`IsLoading` | `is_loading` 在最新 generation 的查询结束时复位；旧查询完成不得改它 |
| `browse.generation` | `u64`（或查询取消令牌+代号） | `_generation`、`_reloadCancellation` | 每次 `Reload` 递增并取消上一次查询；返回结果时 generation 不匹配即丢弃 |
| `browse.pending_reload_anchor` | `{ preserve_selection: bool, keep_scroll_position: bool, missing_progress: bool }` | `ReloadAsync(preserveSelection, keepScrollPosition, missingProgress)` 参数 | 记录本次重载的锚点策略（会话/选中 id、滚动锚点 id 在同一次调用内直接传给后台任务） |
| `browse.verified_paths` | `HashSet<String>`（键 `"{kind}:{stored_path}"`） | `_verifiedPaths`（`BrowseViewModel.cs:28,1170-1249`） | 每个路径每会话只查一次 `File::exists`；显式刷新调用 `clear_file_verification`；每 48 条一批、批间可取消 |
| `browse.error_text` | `Option<String>`（或直接写 `library.status_text`） | `ErrorOccurred` 事件 | 读取媒体失败等可恢复错误显示到状态栏 |

**派生值（不单独存字段，由视图/纯函数计算）**：`has_query_filters`（搜索/评分/标签任一）、`has_filters`（再加文件夹筛选）、`is_empty_result`、`is_empty_library`、`empty_message`（按有无查询条件与文件夹类型区分三种文案）、`drop_target_label`（默认目标取文件夹树当前库内文件夹，否则资源库根目录）、`tag_filter_summary`、`result_count_text`、`zoom_label`、`is_random_sort`。

**关联标签字典**：`browse.filter_tags`（标签名+媒体计数+勾选）由 `catalog.tags` 与 `browse.checked_filter_tag_ids` 派生，按名称 `CurrentCultureIgnoreCase` 排序；不再保存 `TagFilterItemViewModel` 集合。

### 1.4 选择与锚点（来源：`BrowseViewModel.cs:255-266,570-658,782-803`）

| 字段 | 类型要点 | 旧来源 | 规则 |
| --- | --- | --- | --- |
| `browse.selection.selected_ids` | `HashSet<i64>`（或条目上的 `is_selected`） | `MediaItemViewModel.IsSelected` | 遍历显示顺序 `items` 过滤得到 `selected_items`；多选操作（批量重命名/移动/移出/加标签/移除标签）都按**当前显示顺序**处理 |
| `browse.selection.primary_id` | `Option<i64>` | `PrimarySelected` | 主选中项决定预览与详情主项；Ctrl 取消选中时回落到最后一个仍选中的条目（`Items.LastOrDefault(IsSelected)`）；整表重建后若主选中 id 仍在且选中则保留，否则取第一个选中项 |
| `browse.selection.anchor_id` | `Option<i64>` | `_selectionAnchor` | Shift 范围选择锚点；普通点击与 Ctrl 切换都更新锚点；整表重建后锚点重置为 `primary_id`（无选中则 None） |
| `browse.selection.suppress_change` | `bool`（可选，仅状态内部簿记） | `_suppressSelectionEvents` | 批量修改选择时抑制中间通知；一次性重建后比较选择集合是否变化再决定是否触发预览/详情刷新 |

**交互规则**：
- 普通点击：只选中该项，更新锚点与主选中。
- Ctrl 点击：切换该项；锚点设为该项；主选中 = 该项若选中，否则最后一个选中项。
- Shift 点击：以锚点到点击项的显示索引闭区间选中；不按 Ctrl 时先清空其他选中；主选中为点击项。
- Ctrl+A 全选（主选中保持原值，无则取首项；锚点同）；Esc 清空选择；方向键网格导航：左右 ±1、上下 ±每行数（`items_per_row`）、Home/End、PageUp/PageDown 步长 `items_per_row*5`；无选中时任意方向键从 0 开始。
- 明确定位（`SelectById`）：按 id 在当前结果中选中该项并请求滚动到其所在行；找不到返回 false 并给状态栏提示。

### 1.5 显示顺序与滚动、缩放（来源：`BrowseViewModel.cs`、`BrowseZoom.cs`、`rune-ui` spike §2.2）

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| 显示顺序 | `browse.items` 的 `Vec` 顺序本身 | `Items` / `Rows` | 随机顺序由 `MediaQuery.RandomSeed` 在后端（SQLite worker）洗牌；UI 不重排；批量重命名取 `selected_items` 的顺序即此显示顺序 |
| `browse.items_per_row` | `u8`（2..=10，默认 5；与 `settings.items_per_row` 同步） | `BrowseViewModel.ItemsPerRow`、`SetItemsPerRow` | Ctrl+滚轮与滑块调整；改变时持久化；不改变筛选/排序/选中；换列须同时更新虚拟行 key/版本并用锚点滚动保持顶部条目 |
| `browse.scroll.top_row` / `scroll_offset_probe` | `top_row: usize` 普通字段 + `Rc<Cell<f32>>` 非响应式滚动探针 | `_topRow`、`SetTopRow`、`ScrollToRowRequested`、`rune-ui` 的 `ScrollProbe` | 当前视口顶部行用于重建/缩放锚点；滚动偏移用探针记录（`El::on_scroll_offset` 捕获 `Rc<Cell>`，不触发视图重建）；重建列表后用 `Tx::scroll_to_instant("browse-grid-scroll", 0, row*pitch)` 恢复顶部行（旧版为绕开 WPF 视口夹取的历史修复） |
| `browse.scroll.pending_scroll` | `Option<ScrollTarget::{Row(usize), Item(i64), Anchor(i64)}>` | `RequestScrollToRow(scrollRow, scrollAnchorId)` | `keep_scroll_position=true` 时按重建前顶部条目 id 找到新行；缩放时按旧 pitch/列数求顶部条目再求新行；动作执行后清空 |
| `browse.scroll.layout_probe` | `Rc<Cell<LayoutMetrics>>`（`pane_width`、`grid_viewport_height`、`offset_y` 等，非响应式） | `_viewportWidth`、`UpdateViewportWidth`、`UpdateCardMetrics` | 视图每帧写入探针，处理器读取而不触发重建（rune-ui spike §2.1 的 `LayoutProbe` 做法）；`card_width`、`thumbnail_height`（`round(card_width*9/16)`）、`card_height`（`+52` 文本区）、`row_height`（`+12` 间距）由 `viewport_width` 与列数派生，卡片宽度无上限、最小 72；行高必须与虚拟行 `estimated_row_height` 完全一致（把 12 间距计入行高，如 `.h(pitch).pb(12)` 或用无 gap 的行内布局） |
| `browse.zoom_anchor` | 由 `pending_scroll` 承载 | `SetItemsPerRow` 的 `topItem` 计算 | 记录换列前顶部条目索引；新列数下 `row = idx/new_cols`，`scroll_to_instant` 到 `row*new_pitch` |

> 拆分线：`BrowseViewModel` 的 `CardWidth/ThumbnailHeight/CardHeight/RowHeight` 不再作为需要通知的 ObservableProperty；它们从非响应式布局探针 + 普通状态 `items_per_row` 计算，避免窗口拖动时反复触发整树重建。

### 1.6 预览与播放（来源：`PreviewViewModel.cs`、`MediaMarkerViewModel.cs`、`PlaybackRates.cs`、`MediaMarker.cs`）

每个预览实例用同一个 `PreviewState` 类型描述；主预览放在 `AppState.preview`，查重窗口的第二个实例放在 `duplicate.preview`（`marker_editing_enabled=false`，`AutoPlayAnimation=true` 语义一致）。

**身份与加载**

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `identity` | `Option<PreviewMediaKey>`：`library_root` + `record.id` + `record.stored_path`（或保存 `(LibraryId, MediaId, StoredPath)`） | `_library`、`_record`、`IsSameMedia`（`PreviewViewModel.cs:403-421`） | 浏览区重建产生的同媒体新记录对象不重启预览（只替换记录引用）；判断同一媒体必须比 id 与存储路径 |
| `kind_flags`（派生） | 无字段 | `HasMedia/IsImage/IsVideo/ShowImage/ShowVideo/ShowVideoView/ShowHint/IsAnimatedImage` | `show_video` 为 bool 状态；派生展示模式 |
| `is_loading` / `message` | `bool` / `Option<String>` | `IsLoading`、`Message` | 面板错误文案，如“文件不存在。”“无法解码此图片。”“播放出错，无法显示此视频。” |
| `load_token` | `u64` 或取消句柄 | `_loadCancellation` | 图片/封面/标记/时长加载的当前代号；完成时检查仍为当前且媒体未切换，否则释放解码结果 |

**静态图与动图**

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `image.pixels` | `Option<Pixels>`（当前显示帧/静态图；由界面持有，可被 `region` 读取） | `_image: SKBitmap?`、`ImageChanged` 事件 | 后台解码成直通 alpha RGBA8 后构造 `Pixels::from_rgba` / `from_shared`；从 `image-preview` spike 对齐：EXIF 已在解码阶段摆正，宽高即显示宽高 |
| `image.is_thumbnail` | `bool` | `_imageIsThumbnail` | 视频封面缩略图不允许缩放/平移 |
| `image.display_size` | `(u32, u32)` | `DisplayWidth/DisplayHeight` | 摆正后的像素尺寸，用于适应与平移夹取 |
| `image.zoom` | `Live<f32>`（普通字段初值 1.0） | `Zoom`、`ZoomBy`、`ToggleFit` | 范围 `1..=8`（适应为 1、最大 8 倍适应）；双击在适应与 1:1（`1/fit` 夹到 1..8）间切换；旧版缩放/平移是属性通知，Rune 用 `Live<f32>` + `live_scale`/`live_offset` |
| `image.offset` | `Live<[f32; 2]>` | `OffsetX/OffsetY`、`PanBy` | 平移量（逻辑点），按显示尺寸×fit×zoom 与视口尺寸夹取；拖动处理器 `tx.live_only()` |
| `image.viewport` | 非响应式布局探针中的面板尺寸（宽/高，逻辑点） | `_viewportWidth/_viewportHeight`、`SetViewportSize` | 解码上限沿用旧版：`clamp(longest_side*4, 512, 4096)`，但最后传给解码器的是**面板相关上限**（image-preview spike §8 建议按面板物理像素取更小上限以减少内存；具体系数待确认） |
| `animation` | `Option<AnimationState>`：`frames: Vec<Arc<[u8]>>`（或已上传 `Pixels` 列表）、`durations_ms: Vec<u32>`、`cycle_ms: u64`、`play_count: Option<u32>`（None=无限；Some(n)=GIF 额外重复次数+1）、`frame_index: usize`、`elapsed_origin: Instant/clock`、`is_playing: bool`、`finished: bool` | `_animation: AnimatedImage?`、`_animationFrame`、`_animationClock`、`IsAnimationPlaying` | 仅在 `MediaFormats::supports_animation`（gif/webp/png/avif）时先尝试动图，只有一帧则走静态图；选中即自动播放（restart） |
| `animation.visible_frame` | `Tracked<Option<Pixels>>` 或由 `frame_index` + 帧表经 `region` 派生 | `_image` 切换 + `ImageChanged` | 帧切换不能重建整棵树：用 `poll` + `tx.wake_after(帧间隔)` 在 UI 线程切换（不改 mpv/后台），只让帧订阅区域失效（详见 §5.4） |

**视频与 mpv 播放**

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `video.current_path` | `Option<String/PathBuf>` | `_currentVideoPath`、`_record.ResolvePath` | 选中视频时解析路径并存在性检查；不触发 mpv 创建 |
| `video.show_video` | `bool` | `ShowVideo` | false 显示封面缩略图；true 显示 `native_view` 视频视图（用户点击播放或无法生成封面时进入） |
| `video.is_playing` / `is_muted` | `bool` / `bool` | `IsPlaying`、`IsMuted` | 低频率；来自播放器事件与用户操作；播放按钮文本派生 |
| `video.volume` | `i32`（0..=100，默认 80）+ 高频 `Live<f32>` 绑定 | `Volume`、`AdjustVolume`、`VolumeUp/Down` | 方向键 ±5；调高音量自动取消静音；监听器写入 mpv `volume`/`mute` |
| `video.seek_fraction` / `video.time_text` | `Live<f32>`（0..=1 或千分比）+ `LiveText` | `SeekValue`（0..1000）、`TimeText` | 播放计时器/事件约每 100–250 ms 合并刷新（旧版 `DispatcherTimer` 250 ms）；拖动滑块期间 `is_seeking=true` 不被定时刷新覆盖；`TimeText` 由 `LiveText::set` 更新 |
| `video.is_seeking` | `bool` | `IsSeeking`（视图置位） | 拖动中被拖位置优先；释放时精确 seek（先用 keyframe 预览、释放时 `seek <秒> absolute+exact`） |
| `video.playback_rate` | `f64`（档位 0.5/0.75/1/1.25/1.5/2，经 `PlaybackRates::normalize` 吸附，持久化到 `settings.playbackRate`） | `SelectedPlaybackRate`、`PlaybackRate`、`SpeedUp/Down` | 始终是合法档位；切换倍速立即下发 mpv `speed` 且 `audio-pitch-correction=yes`，保存设置；状态栏提示“播放速度 X×” |
| `video.applied_playback_rate` | `Option<f64>` / NaN 哨兵 | `_applied_playback_rate` | 播放器尚未加载输入时记录“需重新应用”；loadfile/Playing 后补设 |
| `video.playback_started` | `bool` | `_playbackStarted` | 当前文件是否已发过 loadfile/开始过；决定播放键是重新 loadfile 还是 `pause` 切换 |
| `video.marker_duration_ms` | `i64` | `_markerDurationMs` | 先由 DB 元数据时长、播放器 `duration` 更新；用于时间文本与标记条比例 |
| `video.pending_seek_ms` | `i64`（-1 表示无） | `_pendingSeekMs` | 标记跳转时播放器尚未就绪就先记下，等 `duration` 可用后执行；显式拖动/快进快退会丢弃待处理跳转 |
| `video.markers` | `Vec<MarkerState { id, media_id, position_ms, note }>`（按 `position_ms,id` 排序）+ `marker_editing_enabled: bool` + `marker_version: u32` | `Markers`、`MediaMarkerViewModel`、`MarkerEditingEnabled`、`_markerMediaId`、`_markerVersion` | 仅视频且启用编辑时按媒体 id 从库加载（即使文件缺失也加载）；加载结果回来时若媒体变了或版本已推进（期间增删改）则丢弃；备注规范化（trim，≤200 字）在 core 规则/存储 |
| `video.playback_lease` | `Option<PlaybackLease>`（RAII；Drop 时释放） | `_playbackLease`、`AcquirePlaybackLease/ReleasePlaybackLease` | 指向共享 `MediaPlaybackCoordinator`；持有即“正在占用此文件”，暂停不释放 |
| `video.mpv_slot` | `Option<MpvSlot>`：`{ mpv: Option<MpvPlayer>, hwnd: Option<OwnedChildHwnd>, slot: NativeView }`（字段顺序固定，见 §4） | `_libVlc/_player/_media`（LibVLC）替换为 libmpv 槽 | 懒创建：选中视频/首次播放前不创建 mpv；主预览在停止后保留 mpv 句柄与窗口；查重窗口关闭时整体销毁（§4） |
| `video.pending_marker`（可选） | 记录“标记跳转失败/弹窗中的位置” | `AddMarkerAsync` 在弹窗之前捕获 `position`，弹窗取消不添加 | 添加标记使用**点击按钮时**的位置；弹窗确认后按捕获位置写库并插入列表 |

**进度标记交互规则**：添加按钮仅在 `is_video && media_loaded`（旧版 `_media is not null`）可用；点击后先读当前位置再弹输入框（取消不添加）；标记块/圆点按位置排序并可与视频时长映射比例；点击标记先确保视频画面并开始/继续播放再跳转（旧版源码在 `_player/_media` 为空时只提示“视频尚未准备好，无法跳转”，与 `docs/ARCHITECTURE.md` §4.5 的描述有差异，见 §9 待确认）；`MarkerEditingEnabled=false` 时隐藏标记条且不读标记表（查重窗口）。

### 1.7 详情、评分与标签（来源：`DetailViewModel.cs`、`StarViewModel.cs`、`TagAssignmentViewModel.cs`、`AppSettings.RatingNote`）

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `detail.selected_ids` / `primary_id` | `Vec<i64>` / `Option<i64>` | `_selected`、`Primary`、`SelectionCount` | 直接由浏览选择事件写入；多选时详情只显示数量与并集标签，不加载元数据 |
| `detail.metadata_loading` | `bool` | `IsMetadataLoading` | 单选中加载中；同一媒体重建传入时保留当前文本（`keepCurrentText`），不退回“读取中…” |
| `detail.metadata_token` | `u64`/取消句柄 | `_metadataCancellation` | 切换选中即取消；DB 无元数据行且文件存在时经 MetadataService 提取并保存，成功后通知预览更新时长（`MetadataResolved` 语义） |
| `detail.metadata_texts` | 可由 `primary.metadata` 派生，或缓存格式化字符串（resolution/duration/video_codec/audio_codec/bitrate/frame_rate，缺失为“—”） | `ResolutionText` 等 6 个属性 | 建议由纯格式化函数从 `Option<MediaMetadata>` 派生；加载中显示“读取中…”，多选/无选中显示“—” |
| 文件信息文本 | 派生自主选中项记录（FileName/Kind/Size/LastWriteTime/Extension/FilePath/LocationLabel/FolderLabel） | `DetailViewModel.UpdateFileInfo` | 文件夹标签走 `RevealRules::folder_label`；可定位条件走 `RevealRules::can_reveal`（库根目录文件无节点不可点） |
| `detail.rating_note` | `String`（与 `settings.ratingNote` 同步；规范化 trim、≤2000 字） | `DetailViewModel.RatingNote`、`RatingNoteRules.Normalize` | 全局唯一备注，不属于媒体/资源库；悬停 Tooltip（无备注显示提示），保存后写设置并给状态栏提示 |
| 星级 | 派生：`primary.rating`（0..5） | `Stars`（5 个 `StarViewModel`） | 点击第 N 星：若主选中当前评分 == N 则清为 0，否则设为 N（夹 0..5）；写入选中全部 id，并同步更新条目 `rating`；`rating_summary` 派生（“N 星”/“未评分”） |
| `detail.assigned_tags`（派生） | `Vec<TagAssignment { tag_id, name, is_partial }>`：选中项标签并集，按名称 `CurrentCultureIgnoreCase` 排序 | `AssignedTags`、`RebuildAssignedTags` | `is_partial = with_tag_count < selected_count`；标签块文本部分时带“（部分）”；移除 × 从所有选中项移除该标签；添加标签先计算 assigned（全部选中项都有）与 partiallyAssigned（仅部分有）交给标签选择框，确认后只添加新勾选标签并刷新标签字典与浏览条目 |
| 标签面板派生 | `has_tags`、`show_tag_hint`、`has_assigned_tags`、`show_no_assigned_tags_hint` | 同名属性 | 字典为空提示“请先在标签管理中添加标签”；有标签但选中项无标签提示点击添加 |

操作后刷新：评分/标签变更同时更新 `browse.items` 中对应条目的 `rating`/`tags`，并刷新 `catalog`（标签计数）与筛选列表（旧版 `RefreshTagsAsync` 读取全部标签、分组、`GetAllMediaTags`）；`is_library_empty` 等派生同步更新。

### 1.8 标签字典与标签管理（来源：`TagManagerViewModel.cs`、`TagGroupRules.cs`、`TagGroupNodeViewModel.cs`、`TagRowViewModel.cs`、`TagGroupOptionViewModel.cs`、`TagMoveTargetViewModel.cs`）

**共享字典 `catalog`**（浏览筛选、详情、标签管理、标签选择器共用同一份资源库级字典）：

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `catalog.tags` | `Vec<Tag { id, name, group_id: Option<i64>, media_count: i32 }>` | `ILibraryStore.GetTagsAsync`、`TagManagerViewModel._groups` 的输入 | 资源库级字典，只能在标签管理中新建；标签计数随关联变化刷新 |
| `catalog.tag_groups` | `Vec<TagGroup { id, name }>` | `GetTagGroupsAsync` | 按名称自然排序展示；分组只用于整理，不影响筛选与媒体标签 |
| `catalog.loaded` / `revision` | `bool` / `u64` | `SetTags`/`RefreshTagsAsync` | 用于 memo/region 失效；刷新标签后递增 |

**标签管理界面状态 `tag_manager`**：

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `collapsed_sections` | `HashSet<i64>`（`TagGroupRules::UNGROUPED_KEY` 表示未分组） | `TagManagerViewModel._collapsedSections` | 初始全部展开；刷新时清理已不存在的分组键；切换资源库清空；新建/移动标签后展开目标分组 |
| `selected_target_group` | `Option<i64>`（None=未分组） | `SelectedTargetGroup` | “添加到”下拉框；刷新后保留所选分组，分组被删则回退未分组；资源库无任何分组时不显示该选择框，但内部仍可视为未分组 |
| `new_tag_edit` | `TextEdit` | `NewTagName` | 新建标签后清空；空名不提交；重名/非法由存储返回错误弹窗 |
| 派生视图数据 | `sections`：`TagGroupRules::Build(tags, groups, collapsed_sections)` 结果（每分区 `id/name/show_header/is_expanded/rows`，每行 `tag` 与 `move_targets`）；`target_groups`：`BuildOptions(groups)`；`has_content`、`has_groups` | `Sections`、`TargetGroups`、`HasContent`、`HasGroups`、`TagGroupRules` | 分区标题栏仅当有分组时显示（无分组时未分组数据平铺无标题）；`move_targets` 列出除当前所属外的其他分组（已归组时含“未分组”）；标签行命令直接变成对 `tag_manager`/状态方法的调用 |

**规则下沉**：`TagGroupRules`（`Build`、`BuildOptions`、`BuildMoveTargets`、自然排序、折叠键与 `UngroupedKey`）放 `frameshelf-core::rules::tag_group`；删除标签/删除分组的前置影响计数与确认文案由 UI 状态决定；删除分组只置空 `group_id`、标签保留（DATA_COMPATIBILITY §3.2.5）。

### 1.9 对话框（来源：`NewLibraryDialogViewModel.cs`、`ImportDialogViewModel.cs`、`MoveToDialogViewModel.cs`、`TagPickerDialogViewModel.cs`、`DuplicateVideosDialogViewModel.cs`、`DuplicateGroupViewModel.cs`、`DuplicateItemViewModel.cs`、`TextPromptDialog`、`RatingNoteDialog`、`DialogService.cs`、`Tray` 不涉及）

主窗口内模态/弹窗状态建议用枚举（或各 `Option<...>` 槽位）：

```rust
pub enum DialogState {
    NewLibrary(NewLibraryDialogState),
    Import(ImportDialogState),
    MoveTo(MoveToDialogState),
    TagPicker(TagPickerDialogState),
    TextPrompt(TextPromptDialogState),   // 单行：新建/重命名文件夹、文件、标签、分组、标记备注
    RatingNote(RatingNoteDialogState),   // 多行：全局评分备注
}
```

`DuplicateWindowState` 单列为第二窗口状态（§3.4），`message: Option<MessageState>` 用于确认/错误消息框（旧版 `IDialogService.Confirm/ShowError`；可能叠加在导入弹窗之上，因旧版 `MessageBox` 以主窗口为 Owner）。

| 对话框 | 字段（类型要点） | 旧来源 |
| --- | --- | --- |
| 新建资源库 `NewLibraryDialogState` | `folder_path: String`、`name_edit: TextEdit`、`error_text: Option<String>`、`last_suggested_name: String`（簿记）；结果 `NewLibraryRequest { folder_path, name }` | `NewLibraryDialogViewModel`：浏览文件夹只在 Name 为空或等于上次建议名时按新目录名重填；确认时 trim，目录为空/不存在报错，名称为空回退目录名；目录名取去尾分隔符后的最后一段 |
| 导入 `ImportDialogState` | `sources: Vec<PathBuf>`（忽略大小写去重、保留插入顺序）、`selected_source: Option<usize>`、`target_folder: Option<String>`（构造时取文件夹树当前库内文件夹，外部引用/根则 None）、`candidate_count: usize`、`candidate_text: String`、`is_enumerating: bool`、`is_copy_mode: bool`、`is_move_mode: bool`（不变量：至多一个为真，默认真复制；引用=两者皆假；复制/剪切互斥清除）、`is_running: bool`、`ran_mode: Option<ImportMode>`、`summary_text`、`progress_text`、`current_file_text`、`progress_value: f64`、`has_errors: bool`、`errors: Vec<String>`、`was_started: bool`、`candidate_cancel`、`import_cancel` | `ImportDialogViewModel`：`TextMode = ran_mode ?? selected_mode`，进度/结果文案描述实际执行模式；`can_choose_mode = !is_running`；剪切开始前二次确认并在确认后才置 `ran_mode`/`was_started`；候选枚举每次来源变化取消上一次；拖放导入的 3 条目标路径规则保持不变；取消导入保留已导入条目；剪切全部成功且无跳过/失败时结果追加“原文件已从原位置移走。” |
| 移动到 `MoveToDialogState` | `roots: Vec<FolderNode>`（根为“资源库根目录”）、`selected: Option<FolderKey>`、`error_text`、`result: Option<MoveToRequest>`；初始展开到 `initial_folder`（多选取主选中若在移动集合中，否则第一个可移动文件的文件夹；外部引用不计入）；根节点展开、其余按 `FolderTreeRules` 自然排序、不套用手动顺序 | `MoveToDialogViewModel`、`MoveToDialogViewModel.SourceFolder` |
| 添加标签 `TagPickerDialogState` | `tags/groups` 输入快照或直接读 `catalog` + 构造参数；`assigned_ids`（全部选中项都有）、`partially_assigned_ids`（仅部分有）、`media_count`、`items: Vec<{tag_id, group_id, is_assigned, is_partially_assigned, is_checked}>`（初始是否勾选=is_assigned）、`search_edit: TextEdit`、`show_assigned_tags: bool`、`collapsed_sections: HashSet<i64>`、`result: Vec<Tag>` | `TagPickerDialogViewModel`：默认隐藏已应用标签；搜索词匹配标签名或所属分组名；搜索中所有分区强制展开且不记录折叠事件；只显示有匹配项的分组；确认只返回“已勾选且未应用”的标签，未选则提示“请至少选择一个要添加的标签。”；摘要“已选择 N 个标签”/“还未选择标签”；空态文案三态 |
| 文本输入 `TextPromptDialogState` | `title: String`、`label/hint: String`、`edit: TextEdit`（单行 `.single_line()`）、`initial_value`；结果 `Option<String>`（取消为 None） | `DialogService.PromptText`、`TextPromptDialog`；调用方负责空值/非法字符/保留名校验（文件夹/标签/分组/标记备注等规则在 core） |
| 评分备注 `RatingNoteDialogState` | `edit: TextEdit`（多行 `TextArea`）、`initial_value`；结果 `Option<String>` | `DialogService.PromptRatingNote`、`RatingNoteDialog`、`RatingNoteRules`（保存时 trim 并截断到 2000 字；空表示清除） |
| 消息框 `MessageState` | `kind: Confirm/Error`、`title: String`、`message: String`、`confirm_label`；Confirm 需要 Yes/No 结果回调或 `result: Option<bool>` | `IDialogService.Confirm/ShowError`、`DialogService.ShowMessage`（旧版确认框为 YesNo+警告图标，错误为 OK+错误图标） |

**查重窗口 `DuplicateWindowState`**（既是第二窗口内容，也包含结果窗口状态）：

| 字段 | 类型要点 | 旧来源 | 说明 |
| --- | --- | --- | --- |
| `scope` | `folder: String`（选中库内文件夹相对路径）、`include_subfolders: bool`、`compare_thumbnails: bool` | `DuplicateVideosDialogViewModel._folder`、`IncludeSubfolders`、`CompareThumbnails` | 入口只在文件夹树选中真实库内文件夹时可用；改变范围/切换画面比对会重新 `Scan`；`folder_label`=根目录时显示“资源库根目录” |
| `selected_tolerance` | `DuplicateToleranceOption { tolerance_ms, label }`，默认 1000；吸附选项 `{0,200,500,1000}` 取不超过值的最大项，负值落到 0 | `SelectedTolerance`、`DuplicateScanRules.ResolveTolerance`、`settings.duplicateToleranceMs` | 改变容差立即持久化；已有结果时只用缓存候选 `RebuildGroups()` 重新分组，不读盘 |
| 扫描状态 | `is_scanning`、`scan_percent`、`scan_text`、`summary_text`、`detail_text`、`empty_message`、`scan_error: Option<String>`、`scan_cancelled: bool`、`result: Option<DuplicateScanResult>`、`candidates: Vec<DuplicateCandidate>` | 同名属性、`_result`、`_scanError`、`_scanCancelled`、`_candidates` | 阶段文案：`MeasuringDurations`→“正在采集视频时长 N/M”，`ComparingThumbnails`→“正在比对画面 N/M”，`Grouping`→“正在比对时长…”；扫描开始先 `ClearResult`（不保留旧分组）；`scan_generation`/`scan_cancellation` 防旧扫描覆盖新扫描 |
| 手动分组 | `manual_groups: Vec<ManualGroup { media_ids: Vec<i64>, keep_id: i64 /*0=未指定*/ }>` | `DuplicateVideosDialogViewModel._manualGroups`（`:1051-1057`） | 合并：取选中行 id 去重，扩展既有包含全部 id 的手动组（保留原 KeepId），把 id 从其他手动组移除并删除不足 2 人的组，新组 KeepId=0（重建时按组内最大选建议保留）；取消合并：删除包含所选行的手动组；设为保留：更新当前项所属手动组 KeepId 并重建；手动组优先于自动分组，按组内最短时长、手动组优先于自动组排序插回；成员 id 在重新扫描后自动丢弃，不足 2 人消失 |
| 结果视图模型（派生/存储混合） | `groups: Vec<DuplicateGroupState { visual_kind, anchor_ms, is_expanded: bool /*默认 true*/, items: Vec<DuplicateItemState> }>`；条目含 `candidate`、`is_checked: bool`、`is_current: bool`、`is_selected: bool`、`thumbnail_requested: bool` | `Groups`、`DuplicateGroupViewModel`、`DuplicateItemViewModel` | 默认勾选：`!is_alone && !is_suggested_keep && (is_manual || !is_visually_different)`；`is_alone` 来自 `VisualKind::SinglePicture`；`is_selected` 只用于合并多选、与 `is_checked` 独立；组内提示文案/相似度/相对大小由纯规则与格式化函数派生；`is_checked` 改变更新 `selected_count/selected_size/selection_text/can_remove` |
| 行选择与预览 | `selection_anchor: Option<i64>`、`current_item: Option<i64>`、`preview: PreviewState`（独立播放器实例，`marker_editing_enabled=false`） | `_selectionAnchor`、`CurrentItem`、`Preview` | 行点击规则与浏览多选一致（Ctrl 切换、Shift 区间、普通单选）且始终切换预览；↑/↓ 换行、Space 播放暂停、←/→ ±5s、Esc 关闭；双击默认程序打开；预览不显示进度标记条也不读标记表 |
| 命令结果 | `result: Option<DuplicateDialogResult::{Remove(Vec<MediaRecord>), Reveal(MediaRecord)}>`（或 `CloseAction`）、`close_requested` | `Result`、`CloseRequested`、`Reveal/RemoveSelected/OpenExternal/Close/CancelScan/Rescan` | 移出：收集勾选项 → 关闭窗口 → 主窗口确认后走 `RemoveRecordsAsync`；定位：关闭窗口并 `RevealInBrowserAsync`；关闭时先销毁第二播放器/释放文件句柄再执行移出 |
| 布局 | `preview_ratio: f64`（`settings.duplicatePreviewRatio`，默认 0.3134，夹 [0.15,0.75]）、窗口尺寸键 `duplicateVideos` | `DialogService.ShowDuplicateVideosDialog`、`RememberDuplicateSplit` | 左栏结果最小宽 560、右栏预览最小宽 340（`DuplicateVideosDialog.xaml:97-99`）；窗口默认 1360×900、最小 1000×640；关闭时保存分隔比例与窗口尺寸 |

### 1.10 长任务进度（来源：`MainViewModel.cs:146-175,1627-1715`、`ImportDialogViewModel.cs`、`docs/ARCHITECTURE.md` §4.6）

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `progress.operation` | `Option<StatusProgress { text, completed, total, percent, is_indeterminate }>` | 显式命令（移动/移出/删除文件夹/打开或刷新读取/批量重命名/丢失文件检查）占用；`show_progress(text, completed, total)`、`show_indeterminate(text)`、`clear_operation_progress()` |
| `progress.metadata_index` | `MetadataIndexUi { scope, text, percent }` | 低优先级常驻任务；操作进行中被遮住但继续更新，操作结束自动重新显示 |
| 派生状态栏显示 | `status_progress_text`、`status_progress_percent`、`status_progress_is_indeterminate`、`has_status_progress` | 规则：`operation.text` 优先，否则 `metadata_index.text`；`percent` 在 total>0 时 clamp(completed*100/total)；`completed` 包含跳过/失败文件（表示列表走到哪里，不是成功数） |
| `progress.import` | 导入弹窗内的 `progress_text/progress_value/current_file_text` + 主状态栏 `library.import_status_text` | 导入不占用状态栏进度槽（弹窗自身有进度条，状态栏只同步文本） |

**节流与顺序**：后台进度经通道回传，UI 在 `poll` 中按 50–100 ms 合并一次写入 `progress`（终态立即应用、清空时丢弃该操作旧 epoch 的迟到报告）；进度条本身用普通状态即可（变化频率低于 20 Hz），不需要 `Live`。

### 1.11 设置与布局（来源：`AppSettings.cs`、`AppSettingsService.cs`、`MainWindow.xaml.cs`、`DialogSizeMemory.cs`、`WindowSizeRules.cs`、`ColumnRatios.cs`）

`AppState.settings` 保存与 `settings.json` **20 个顶层字段**一一对应的数据（模型在 `frameshelf-core::models::AppSettings`，serde 字段名严格 camelCase；加载/清洗/旧字段换算在 core 的 settings 服务，见 `docs/DATA_COMPATIBILITY.md` §4）。UI 直接读写这份内存副本，并在变更点请求持久化（建议经串行写入任务原子替换临时文件，见 §2.2；旧版为同步 `Save()`）。

| 设置字段（JSON 名） | 在 AppState / UI 中的对应 | 持久化时机与规则 |
| --- | --- | --- |
| `windowWidth/windowHeight/windowLeft/windowTop/windowMaximized` | 启动时恢复为主窗口几何（`App::window_placement`/`on_placement` 或窗口钩子；夹取到主屏工作区且与虚拟屏幕有交集才用保存位置，否则居中；主窗口最小 900×480、默认 1320×840） | 关闭时写回；最大化时保存 `RestoreBounds` 与 `windowMaximized=true`；宽高 ≤0 保留旧值（`MainWindow.xaml.cs:151-200`） |
| `leftColumnRatio` / `rightColumnRatio` | `layout.left_ratio/right_ratio`（中间栏 = 1−两者）；比例归一化 `ColumnRatios.Normalize`：默认 260/1296、380/1296，有限且>0 夹 [0.02,0.85]，两者和>0.90 等比缩小 | 拖动分隔线 Move 时写状态、Up 时保存；旧像素字段 `leftColumnWidth/rightColumnWidth` 只在 core 加载时换算（`shared = max(1, windowWidth-10)`，覆盖比例字段后清空，保存不再写） |
| `leftTopRatio` / `rightTopRatio` | `layout.left_top_ratio/right_top_ratio`（默认 0.6，夹 [0.15,0.85]，非有限回退 0.6） | 拖动结束/关闭时保存；恢复时 `ApplyRatio` 同样夹取 |
| `itemsPerRow` | `browse.items_per_row`（2..=10，默认 5；`BrowseZoom.Clamp`） | 缩放变化时立即保存（旧版 `SetItemsPerRow(persist:true)`） |
| `ffmpegPath` | `settings.ffmpeg_path: Option<String>`（空串→None；仅空白保留；使用时空则从 PATH 找 ffmpeg） | 由设置服务/界面修改后保存；缩略图服务读取生成命令 |
| `playbackRate` | `preview.video.playback_rate`（档位吸附，默认 1.0） | 选择变化时保存（`PreviewViewModel.PersistPlaybackRate`） |
| `ratingNote` | `detail.rating_note`（trim，≤2000，默认空串） | 评分备注弹窗确认后保存 |
| `thumbnailCacheLimitBytes` | `settings.thumbnail_cache_limit_bytes`（默认 1 GiB；0 不限；负数回退默认） | 设置变更保存；缩略图服务检查上限时读取 |
| `duplicateToleranceMs` | `duplicate.selected_tolerance`（吸附 {0,200,500,1000}，默认 1000） | 容差变化立即保存 |
| `duplicatePreviewRatio` | `duplicate.preview_ratio`（默认 0.3134，夹 [0.15,0.75]） | 查重窗口关闭后保存 |
| `recentLibraries` | `library.recent_libraries`（最多 10，按 path 忽略大小写去重插到最前，`lastOpened=UTC now`；null/空白 path 丢弃，name null→""） | 打开资源库成功、移除失效最近项时保存；启动 `--library` 参数优先于最近库，最近库已失效则移除并跳过自动打开 |
| `dialogSizes` | `settings.dialog_sizes: Map<String, WindowSize>`（键忽略大小写：`duplicateVideos` / `importMedia` / `moveTo` / `tagPicker` 不可改名；读取时键 trim 非空、宽高有限、>0 且 ≤100000 否则丢弃） | 弹窗关闭时按 `WindowSizeRules::try_clamp`（下限=弹窗 MinWidth/MinHeight，缺省 200×150；上限工作区但至少取最小值）写回并保存；显示前同样按当前工作区夹取；恢复尺寸后再居中；最大化时存 RestoreBounds |

**对话框尺寸基线与工作区夹取**（来自各 `Views/*.xaml` 与 `DialogSizeMemory`）：

| 弹窗 | `settings.json` 键 | 默认尺寸 | 最小尺寸 | 备注 |
| --- | --- | --- | --- | --- |
| 导入媒体 `ImportDialog` | `importMedia` | 720×620 | 620×540 | 内容区可滚动；导入运行中不可改模式/不可关闭（`CanClose = !IsRunning`） |
| 移动到 `MoveToDialog` | `moveTo` | 460×480 | 380×360 | 树默认折叠，根展开 |
| 添加标签 `TagPickerDialog` | `tagPicker` | 460×520 | 380×400 | 内容区可滚动 |
| 查重结果 `DuplicateVideosDialog` | `duplicateVideos` | 1360×900 | 1000×640 | 第二 OS 窗口，左右分栏结果最小 560、预览最小 340 |
| 新建资源库 `NewLibraryDialog` | 不记忆尺寸 | 固定宽度、高度随内容自适应 | — | 校验错误出现时窗口跟着变高，按钮不被裁切 |
| 文本输入 `TextPromptDialog` / 评分备注 `RatingNoteDialog` | 不记忆尺寸 | 固定宽度、高度自适应 | — | 单行/多行输入 |

**布局常量**：主窗口最小 900×480；三栏最小宽 140 / 320 / 300（XAML `MainWindow.xaml:179-184`，与 `docs/ARCHITECTURE.md` §4.1 一致；注意 `rune-ui` spike 示例用的 160/280/200 只是演示值，正式实现用 XAML 值）；上下区域最小高 90/90（左）与 110/120（右），上下默认比例 6:4；分隔条视觉 5 px（旧设置换算按 2×5 扣除；Rune 侧可保留 5 px 视觉/8 px 命中区，但换算公式不变）。固定 12 px 卡片间距（最后一张也有右边距）、卡片文本区 52 px、缩略图高 = 卡片宽×9/16（`BrowseViewModel.cs:19-21,1105-1117`）。

**窗口标题/最近库/布局的恢复顺序**：`frameshelf-app` 在 `on_ready` 做非可视启动工作（计划 §2.3）：读取 `--library` 或最近库 → 创建/打开资源库；主窗口位置与几何在构造/`window_placement` 时恢复；`AppState` 初始设置由 core 设置服务读盘得到。

### 1.12 哪些值放普通状态 / `Live` / 后台任务

| 类别 | 具体字段 | 原因与约束 |
| --- | --- | --- |
| **普通状态** | 资源库/文件夹树/查询/选择/详情/标签字典/对话框/进度/缩略图缓存表/延迟动作 | 事件处理器直接改，视图下一帧按正常差异重建；列表与重区域用 `memo`/`region_with` 局部缓存 |
| **`Live<T>`** | `preview.video.seek_fraction`、`preview.video.volume`、`preview.image.zoom`、`preview.image.offset`（`[f32;2]`）、滑块拖动位置/分隔线拖动视觉值（如需） | `LiveValue` 在固定 revision 支持 `f32`、`[f32;2]`、`[f32;4]`、`Color`；通过 `El::live_scale`/`live_offset`/`live_opacity` 绑定，处理器可 `tx.live_only()` 跳过视图重建（`RUNE_API_NOTES` §2.3） |
| **`LiveText`** | `preview.video.time_text`（`00:00 / 00:00`）、必要时长任务节流文本（一般不需要） | `El::live_text`/`live_text_reflow` 在原地绘制最新文本，不重跑视图；等值 `set` 不唤醒订阅者 |
| **`Tracked<T>` / `region` / `memo`** | 动画当前可见帧、缩略图卡片/行、标签分区、详情区文本块、虚拟行内容 | `region` 只追踪闭包内读取的 `Tracked`/布局读；`memo(id, version, build)` 由 id+version 决定重建；`Pixels` 变化通过版本或 `Tracked` 触发绑定更新（§5） |
| **`TextEdit`** | 搜索框、标签管理新标签名、各对话框输入、重命名/备注输入 | Rune `text_input(&TextEdit, ...)` 需要受控模型在视图重建后保持（spike 2.4）；IME 组合态只显示 preedit，Commit 才写模型并触发 `on_input_change` |
| **非响应式探针** | 滚动偏移/视口尺寸/网格布局测量（`Rc<Cell<...>>`/`LayoutProbe`） | 在视图/布局回调中写入，不触发重建（`rune-ui` spike §2.1/2.2） |
| **后台任务私有** | SQLite 连接/事务/游标/worker 线程与队列；缩略图生成队列、串行 gate、STA 线程/COM、`inFlight` 去重表；MediaInfo 句柄；ffmpeg 进程；mpv 核心句柄、事件线程、属性订阅表与命令通道；MetadataIndexer 运行态/游标/批大小 24；DuplicateScan 运行态/游标/阶段；Import 复制/移动中间状态与进度；Settings 写入队列；回收站/Shell 操作工作线程 | UI 只持有可克隆的服务句柄、当前 token/generation、最新进度与结果快照；长任务状态机不放进 `AppState`，避免把 I/O 中间态与界面渲染耦合 |
| **共享服务（`RuntimeMeta`）** | `Arc<dyn LibraryBackendFactory/LibraryService>`、`Arc<ThumbnailService>`、`Arc<MetadataService>`、`Arc<MediaPlaybackCoordinator>`、`Arc<ImportService>`、`Arc<LibraryOrganizer>`、`Arc<DuplicateScanService>`、mpv 动态库句柄；`Waker`、主窗口 `WindowHandle`、`SettingsStore` | 组合根创建并注入；`MediaPlaybackCoordinator` 与 mpv `MpvApi` 提供跨线程同步；后台任务与服务共享 `Arc`，状态只保留引用 |

---

## 2. 状态更新与并发

### 2.1 事件处理器（UI 线程）

- 视图事件处理器签名直接 `&mut AppState`（`on_press`/`on_input_change`/`on_key`/`on_drop_*` 等）；复杂规则写成 `impl AppState` 的状态方法（如 `select_item`, `handle_item_click`, `set_folder_filter`, `rebuild_groups`, `request_reload`），便于单元测试与 headless 测试直接驱动。
- **纯状态逻辑优先可测**：选择、锚点、查询构造、排序随机种子、标签选择器过滤、查重手动合并、批量重命名顺序、显示进度合并等不依赖 Rune 的部分，尽量下沉到 core 规则或 `frameshelf-ui` 的无 Rune 子模块，通过 `AppState` 方法调用。
- `poll` 仅在可见状态确实变化时返回 `true`（`RUNE_API_NOTES` §2.3 与 `rune-ui` spike 性能警告）；只改 `Live`/非响应式探针时用 `tx.live_only()` 或直接不触发提交；在 `poll` 中执行延迟动作（如拖放下一轮、动画帧切换）。
- 视图函数只读 `&AppState`；不在视图函数里读盘、创建任务、弹原生窗口或修改状态。启动时非可视工作放 `App::on_ready`，或由 `on_ready` 通过 `Tx`/状态事件触发后台任务。
- 键盘路由放 `shortcuts.rs` + 区域级 `.on_key`（可聚焦区域）与 `AppSpec::on_key` 窗口级回退；所有页面级处理器开头检查 `tx.text_focused()`，预览/浏览快捷键只在对应区域聚焦且焦点不是滑块/下拉框/文本时生效（记录可参考 `rune-ui` spike §2.6）。

### 2.2 后台任务与回写

| 机制（固定 revision 已核实，见 `RUNE_API_NOTES` §2.8） | 用法 |
| --- | --- |
| `rune::task::spawn(name, work)` | 一次性任务：导入一次执行、移动/移出/删除文件夹、批量重命名、查重扫描阶段、文件缺失检查单批、缩略图生成/解码、单文件元数据提取、图片/动图解码 |
| `rune::task::spawn_background` / `spawn_after` | 低优先级/延后任务（如目录大小检查、缩略图缓存清理、设置延迟保存） |
| `rune::task::serve(name, rx, each)` | 长期串行服务：**SQLite 单工作线程**（命令通道→串行执行→回复）、设置写入串行任务（latest snapshot 合并）、可选的缩略图作业调度器。`each` 返回 `ControlFlow::Continue/Break` |
| 独立 `std::thread`（不是共享池） | **mpv 事件线程**（阻塞在 `mpv_wait_event`，长期占用）与 Shell 缩略图的**常驻 STA 线程**（COM 初始化，见 shell spike §线程模型）；两者在 `frameshelf-media` / `frameshelf-platform-win` 内封装 |
| `AppHandle::update` / `update_if` | 后台任务完成后回写 `AppState`（`update_if` 只在谓词满足时提交）。`App`/窗口句柄的取得方式在 Phase 1 核实；**在只能拿到 `AppSpec::setup` 的 `Waker` 时**，采用 spike 已验证的替代：后台结果发送到通道，`AppSpec::poll` 批量排空并直接改 `&mut AppState`（保证 token 校验），再由 `poll` 返回是否变化 / `tx.wake_after` 调度下一帧 |
| `Latest<T>`（`setup` 的 `Waker`） | 查询类 latest-wins 防抖：`Latest::new(waker).debounce(Duration::from_millis(300))`；搜索输入每次变化调用 `request(input, work)`，只接受最新一次结果（`take()` 在 poll 中取回）。`Latest` 与 `Waker` 的 headless 集成行为尚未有测试，Phase 1 先补 spike/测试；查询执行本身仍在后台（SQLite worker），UI 的 300 ms 防抖可用 `Latest` 或 `wake_after_key` 的延迟轮次，二者选一并统一封装 |

**SQLite 单工作线程**：
- `frameshelf-core::store` 内建单个专属线程/`task::serve` worker，独占一个 `rusqlite::Connection`（WAL + 外键）；所有查询/写入/事务（含导入批量事务、媒体查询、元数据 upsert、标签/评分/标记、folder_order）以命令消息排队，严格串行；业务服务（Library/Import/Organizer/Indexer/DuplicateScan）也走该句柄，不在 UI 线程直接读 SQL。
- `LibraryBackend` 句柄可克隆/跨线程传递；请求携带 `generation` 与取消令牌（或取消标志）以支持切换资源库时快速丢弃；结果通道带回 `(generation, payload)`，UI 只在 `generation == current` 时应用。
- 后台工作由同一串行线程序列化文件与数据库 IO（旧版 `BackgroundWork` 的 `SemaphoreSlim(1,1)` + `Task.Run` 语义）；慢盘上避免并发寻道。缩略图服务自己的全局串行 gate 与 Shell STA 线程独立于 SQLite worker，但生成时同样排他（见下）。

### 2.3 取消与过期结果丢弃（token / generation）

每条异步链路必须有明确的所有者与失效判定；完成回调/轮询入口先验真再写状态：

| 链路 | 所有者字段 | 失效规则 |
| --- | --- | --- |
| 资源库会话 | `library.session.generation` + `token` | 打开/关闭/切换时递增 generation、取消旧 token；所有旧查询/后台结果直接丢弃；旧 store 句柄释放排在后台任务退出后（或引用计数归零自动关闭） |
| 浏览查询（筛选/搜索/排序/文件夹） | `browse.generation` + 查询取消令牌 | 新查询取消旧查询；结果回来检查 generation、token、store 仍当前；`is_loading` 只在当前 generation 复位；缺失文件检查分块（48/批）批间检查取消 |
| 详情元数据/索引 | `detail.metadata_token`（或当前 primary id） | 切换选中/关闭资源库取消；返回时 `primary.id` 不匹配或 token 过期则丢弃；预览的标记/时长加载同理用 `load_token`/`marker_version`/`media_id` 校验 |
| 缩略图请求 | 全局 `thumbnails` 每项 `pending_token: u64` + 资源库 generation | 卡片滚出/释放时请求失效；结果到达时若当前 pending_token 不匹配、条目不再存在/资源库已变、条目已缺失则丢弃；`without_thumbnail` 记住失败防止重复请求；旧库 cache 清空 |
| 时长索引 | `library.metadata_index` 的 scope + `MetadataIndexer` 运行态 | 切排序/文件夹/汇总节点/关闭库时 `stop()` 取消当前运行、清空 scope 与进度；迟到的进度事件若 scope 不匹配或不再时长排序则忽略；`Finished` 只有 `indexed>0`、仍是时长排序、文件夹仍选中且 scope 匹配时才触发一次 `Reload(preserve_selection=true, keep_scroll_position=true)` |
| 查重扫描 | `duplicate.scan_generation` + 取消令牌（链接库 token） | 新扫描取消旧扫描（旧任务只取消不立刻释放自己的取消源，让挂起读取返回后自行释放）；进度/结果只在 generation 匹配且窗口未 dispose 时写入；开始新扫描先清空旧结果与预览；关闭窗口取消并等待/丢弃结果 |
| 导入候选/导入 | `candidate_cancel`（每次 Sources 变化取消上一轮）、`import_cancel` | 候选枚举结果只在仍是同一取消对象时写 `CandidateCount/CandidateText`；导入取消保留已登记条目并显示“已取消”；关闭弹窗先取消 |
| 播放器 | 每个 `MpvSlot` 的关闭/销毁标志 + 生命周期代次 | 事件线程发送的事件若对应已销毁槽/已切换文件则丢弃；pending seek 在显式拖动/快进/切媒体时清空 |
| 进度报告 | 每个任务 epoch/操作 id | `progress.operation` 只接受当前 epoch；清空后旧 epoch 的迟到 50–100 ms 进度不能把进度条重新画出来（旧版 `DispatcherProgress` 同步等待要解决的同类问题） |

### 2.4 进度节流（50–100 ms）

- 后台/服务层的进度回调不做逐文件 UI 提交：写入共享的“最新进度”槽（`Mutex<Option<ProgressSample>>` 或通道 latest-only），由 `poll` 按时间门限（50–100 ms，用 `Tx::clock()` 或 `wake_after` 驱动）合并写入 `AppState.progress`；每个任务完成/取消/错误时立即写入终态并清空。
- 旧版行为对照：移动/移出/批量重命名按文件报告 `(total, completed)`，跳过/失败也计入 completed；打开/刷新按 48 条批次报告丢失检查进度，并配合“正在读取资源库文件夹…”/“正在读取媒体…”不确定进度；删除文件夹与读取文件夹树/查询用不确定进度；导入有独立弹窗进度与状态栏文本同步。UI 消费端只做节流，不改变 completed 的语义。
- 时长索引的进度更新（每视频一次）同样节流后再写 `library.metadata_index.text/percent`，但 `Finished` 终态立即处理。查重窗口内扫描进度在弹窗内显示（节流 50–100 ms，阶段文本即时变化）。

### 2.5 播放占用与缩略图/元数据串行（跨线程）

- **`MediaPlaybackCoordinator`**（`frameshelf-core::services::playback_coordinator`，`Arc` 共享）：按规范化完整路径引用计数；`begin_playback(path) -> PlaybackLease`（可重入计数，lease Drop 递减）、`is_playing(path)`、`wait_while_playing(path, cancel)`（异步等待/通知，取消时抛错并清理 waiter）。
- 播放状态机持有 `PlaybackLease`：开始播放前获取；暂停保留；**停止、EOF、出错、切换媒体、关闭查重窗口/应用退出时释放**。两个预览实例播同一文件时计数叠加，只有在无人占用时才唤醒等待者。
- **缩略图生成**（`ThumbnailService`）：`GetThumbnail` 先命中缓存检查（文件存在性/mtime 新鲜度，最多 ±1 s 容差），命中则后台 `touch`（同一文件每分钟最多写一次）；未命中时单飞合并（同 key `inFlight`），生成循环：
  1. `wait_while_playing(media_path, cancel)`；
  2. 取得全局串行生成锁（同一时刻只生成一张，含 Shell/ffmpeg/Skia 回退）；
  3. 再检查 `is_playing(media_path)`，若在等锁期间又开始播放则释放锁回到第 1 步（旧版 `ThumbnailService.GenerateCoreAsync` 语义）；
  4. 生成成功先写同目录 `<id>.<guid>.tmp` 再原子 `File.Move(overwrite)` 为 `<id>.jpg`；随后检查缓存上限（1 GiB → 清到 90%，上限 0 不限）。
- **元数据读取**：`VideoDurationReader.EnsureMetadata` 统一实现（索引器与查重共用）：先 `wait_while_playing(path, cancel)` → `File::exists` 否不写行 → MediaInfo 提取（每个文件独立手柄）→ 失败/空结果仍写一行除 `extracted_at` 外全空的“已分析”记录；文件存在但无可用信息写空行，文件缺失不写。旧版 `DetailViewModel` 直接调用 `IMetadataService` 未经过协调器，新实现统一走协调器/同一读取器（差异见 §9）。
- **文件操作互斥**：显式整理命令（`is_busy=true`）期间不允许刷新/新增整理/拖放导入；重命名、移动、移出、删除文件夹、查重结果移出前必须停止相关预览并确认播放器已卸载文件（mpv stop 后文件句柄释放，spike §6.2 已验证）；文件系统操作在后台执行，进度经节流回 UI，完成后整库重载（`preserve_selection` 按操作类型决定：单个重命名/批量重命名保留，移动/删除/导入不保留）并重新计算时长索引范围。

---

## 3. 组件与视图边界

### 3.1 `frameshelf-ui` 内部分层

```text
frameshelf-ui
├─ app_state.rs          # AppState + 各子状态 + 状态方法（UI 线程，&mut AppState）
├─ runtime.rs（可选）    # RuntimeMeta：Waker/WindowHandle/共享服务 Arc/取消任务登记
├─ theme.rs              # Theme.xaml → Rune token / rune-kit Kit 覆盖
├─ shortcuts.rs          # 键盘路由（浏览/预览/输入焦点上下文）
├─ views/
│   ├─ mod.rs            # main_window 组装：工具栏 + 三栏 + 状态栏 + 主窗口模态层
│   ├─ toolbar.rs        # 资源库名/新建/打开/导入/刷新/重命名/移动/移出/查重/最近库
│   ├─ folder_tree.rs    # 左上文件夹树面板（排序下拉、节点、右键菜单、定位滚动）
│   ├─ tag_manager.rs    # 左下标签管理面板（分组/标签行、添加到分组、右键移动）
│   ├─ browse.rs         # 中栏：筛选工具条 + 虚拟化缩略图网格 + 投放覆盖层 + 重命名条
│   ├─ preview.rs        # 右上：图片画布/动图/视频 native_view+控制条+标记条（复用组件）
│   ├─ detail.rs         # 右下：文件信息/元数据/评分/标签块/评分备注/定位文件夹
│   ├─ status_bar.rs     # 进度条+文本+快捷键提示
│   └─ duplicates_window.rs # 第二窗口：左结果列表 + 右 Preview 复用实例
├─ components/
│   ├─ thumbnail_card.rs # 卡片（缩略图/名称/选中/缺失/评分/标签）
│   ├─ star_rating.rs    # 5 星控件
│   ├─ tag_chip.rs       # 标签块（可移除 ×）
│   ├─ tree_row.rs       # 文件夹树行/标签分区标题行
│   ├─ progress_bar.rs   # 确定/不确定进度条
│   ├─ splitter.rs       # 分隔线拖拽（比例换算）
│   ├─ dialog_shell.rs   # 模态遮罩+对话框壳（标题/内容/底栏/尺寸手柄/默认按钮/焦点归还）
│   └─ preview_image.rs / preview_controls.rs / marker_strip.rs（预览内部可复用件）
├─ dialogs/
│   ├─ mod.rs            # 当前 DialogState → 对应弹窗视图路由；消息框
│   ├─ new_library.rs / import.rs / move_to.rs / tag_picker.rs
│   ├─ text_prompt.rs / rating_note.rs / message.rs
└─ native/（可选）       # Rune 侧封装：native_view 交互辅助、文件对话框调用封装
```

**依赖方向（禁止反向）**：

```
frameshelf-app (组合根：AppSpec、窗口注册、服务实例化、后台接线、CLI)
   ├─ frameshelf-ui
   │     ├─ app_state ──► frameshelf-core (models/rules/traits)   [不依赖 frameshelf-media/platform 具体实现]
   │     ├─ views ──► components + dialogs + theme + shortcuts + app_state
   │     ├─ components ──► app_state + theme (+ 更小组件)
   │     └─ dialogs ──► components + app_state + theme
   ├─ frameshelf-media (实现 core 的多媒体 traits / 提供 mpv 播放器与图片解码)
   └─ frameshelf-platform-win (实现 core 的 Shell/回收站/自然排序/打开定位/窗口 traits)
frameshelf-core ──► 仅标准库 + rusqlite/serde 等纯 Rust 依赖（无 Rune/Windows）
```

- `frameshelf-ui` 的视图不直接引用 `frameshelf-media` / `frameshelf-platform-win` 的 Windows 类型；它只持有 core 抽象（如 `MediaPlayerBackend` / `PlayerFactory`、`ThumbnailGenerator`、`RecycleBin`、`NaturalSort`、`ShellOpen`）以及由 `RuntimeMeta` 注入的共享服务。mpv 槽的句柄类型通过 trait 或 `frameshelf-media` 的公开 API 暴露为不透明句柄 + 回调/通道接口，避免 UI 依赖 `libloading`/`windows`。
- 视图内只做布局与把事件转发到 `AppState` 方法；传 `&AppState` 给子视图函数，不 clone 整份状态。大区域拆成 `.key(..)` + `memo`/`region_with` 子视图；列表每行数据在视图外准备好（只对可见行构建）。

### 3.2 `key` 命名约定

原则：
1. **稳定且语义化**：key 来自实体 id / 路由名，不来自显示文本、索引或随机数；列表重建、排序、缩放后保留身份（选中/展开/焦点状态不串行）。
2. **避免路径语义冲突**：`Runtime::find` 支持用 `/` 分隔的 keyed 后缀查询元素（`RUNE_API_NOTES` §2.9），key 本身不要包含 `/`；Windows 路径中的 `\`、空格、中文统一做确定性编码（建议对 `/`、`\`、`:`、`%` 做百分号转义，或只对路径用 `folder-node-<kind>-<percent-encoded path>`）。
3. **全窗口唯一**：同一挂载树内不能重复（含虚拟行内卡片）；不同窗口/根视图使用不同前缀；对话框根 key 固定便于 headless 测试。
4. **测试锚点**：主要控件同时挂 `.role(..)` / `.label(..)`；key 命名统一 kebab-case，前缀表示所属区域。

| 对象 | key 格式 | 说明 |
| --- | --- | --- |
| 主窗口/区域 | `main-window`、`pane-left`、`pane-center`、`pane-right`、`pane-folder-tree`、`pane-tag-manager`、`pane-preview`、`pane-detail`、`status-bar`、`modal-backdrop` | `pane-*` 已在 Phase 0 冒烟与 rune-ui spike 使用 |
| 分隔线 | `split-left`、`split-right`、`split-left-h`、`split-right-h` | 与 spike 一致；命中区可加宽 |
| 工具栏/浏览工具条 | `toolbar-new-library`、`toolbar-open-library`、`toolbar-import`、`toolbar-refresh`、`toolbar-rename`、`toolbar-move`、`toolbar-remove`、`toolbar-duplicates`；`search-input`、`browse-sort`、`browse-rating-filter`、`browse-tag-filter`、`browse-tag-match`、`browse-zoom`、`browse-shuffle`、`browse-clear-filters`、`browse-rename-input` | 输入框统一 `*-input`；下拉/选择器 `*-combo` 或 `*-filter` |
| 文件夹树 | `folder-node-root`、`folder-node-ref`（外部引用根）、`folder-node-lib-<encoded>`、`folder-node-ref-<encoded>`；行内子控件后缀 `-toggle`/`-count` | 编码后不能含 `/`；根节点 key 固定 |
| 标签管理 | `tag-section-<groupId|ungrouped>`、`tag-row-<tagId>`、`tag-target-group`、`tag-new-name`、`tag-add`、`tag-group-add` | 折叠标题与行 key 分离 |
| 浏览网格 | `browse-grid-scroll`；行 `grid-row-{cols}-{row}`（配合 `.virtual_rows_version(cols)`）；卡片 `card-{media_id}`；缩略图 `thumb-{media_id}` | 行 key 带列数，缩放换列重建行 key（spike 验证）；卡片按媒体 id 保持稳定，避免排序后状态错位（spike 用索引只是假数据） |
| 预览/播放 | `preview-pane`、`preview-title`、`preview-cover`、`preview-image`、`preview-animation-toggle`、`preview-native-view`、`play-toggle`、`stop-button`、`seek-slider`、`volume-slider`、`mute-toggle`、`speed-combo`、`time-text`、`marker-strip`、`marker-{markerId}`、`marker-dot-{markerId}`、`add-marker`、`edit-marker-{id}`、`delete-marker-{id}` | 控制条在视频矩形之外；覆盖视频的 UI 用 anchored/popup（见 §4） |
| 详情 | `detail-pane`、`rating-star-{1..5}`、`rating-note-button`、`tag-chip-{tagId}`、`tag-chip-remove-{tagId}`、`add-tags-button`、`reveal-folder-button`、`detail-<field>` | 字段名固定便于树断言 |
| 模态弹窗 | 根：`dialog-new-library`、`dialog-import`、`dialog-move-to`、`dialog-tag-picker`、`dialog-duplicate-videos`、`dialog-text-prompt`、`dialog-rating-note`、`dialog-message`；通用后缀 `-title`、`-ok`、`-cancel`、`-close`、`-input`、`-error`、`-grip`、`-progress` | 根元素 `.role("dialog").label(title)`，配合 `.modal_tx(...)`/`.on_escape`/`.focus_return`；`dialog-grip` 为尺寸拖拽手柄 |
| 查重第二窗口 | 窗口根 `duplicates-window`；左栏 `duplicates-results`，分组 `dup-group-{index|anchorId}`，行 `dup-row-{media_id}`，右栏复用 `preview-*` 前缀（窗口内唯一） | 第二窗口不依赖主窗口 key 前缀；headless 用 `with_window("duplicates", ..)` 驱动 |
| 拖放覆盖层 | `drop-zone`、`drop-overlay`、`drop-rejected-overlay` | 与 drag-drop spike 一致；覆盖层为投放区绝对定位子元素 |

### 3.3 模态与焦点

- 主窗口根节点按 `AppState.dialog` 追加模态层（spike 2.3 已验证）：`modal-backdrop` 绝对定位铺满根节点，对话框自身挂 `.modal_tx(true, close_fn)`、`.on_escape(close_fn)`、`.focus_return(opener_key)`；初始焦点用 `.autofocus()` 挂到合适的默认按钮/输入框，Enter 触发 `.default_button()`。背景不可交互、模态期间 native_view 自动隐藏由 Rune 处理（spike 风险项：`El::modal` 对宿主隐藏尚未验证，见 §9）。
- 弹窗可优先评估 `rune-kit::Dialog`（若尺寸拖拽/固定底栏/焦点语义满足），否则用自绘 `dialog_shell` 组件复刻上述行为；`rune-kit` 组件 API 尚未在 `RUNE_API_NOTES` 中逐项核实，Phase 1/3 先做小范围验证。
- 文件/文件夹选择用 `Tx::open_file` / `Tx::open_files` / `Tx::open_folder` / `Tx::open_folders`（非阻塞，回调在后续帧执行；**依赖 Rune `native-file-dialog` feature，根 `Cargo.toml` 的 `rune` 依赖已启用**——drag-drop spike §6.1）；`Tx::open_path` 默认程序打开、`Tx::reveal_path` 资源管理器定位（仅做语法校验，业务层先 stat 文件存在）；右键菜单 `Tx::popup_menu`（id 全菜单唯一）；下拉选择器用 `PopupMenu::picker` 或 anchored 自绘浮层。
- 内层对话框（如在导入弹窗之上弹确认框）用独立 `message` 槽；模态层按优先级只渲染最上层或叠加显示，焦点归还栈式返回。

### 3.4 第二窗口（查重窗口）与共享状态

- 打开查重：主窗口 `FindDuplicates` 检查 `has_library && !is_busy && 文件夹树选中真实库内文件夹`，创建 `duplicate: Some(DuplicateWindowState { preview: PreviewState::new_secondary(), .. })`；窗口尺寸从 `settings.dialogSizes["duplicateVideos"]` 经 `WindowSizeRules::try_clamp` 夹取（默认 1360×900、最小 1000×640、上限工作区），左/右分栏比例从 `settings.duplicatePreviewRatio` 恢复（默认 0.3134，夹 [0.15, 0.75]）。
- 打开方式：`Tx::open_shared_window(SharedWindowSpec::new("duplicates", title, (w,h), views::duplicates_window).min_size((1000.0, 640.0)).on_close(on_close))`；窗口视图与主窗口一样直接读写同一 `&AppState`，任一窗口修改状态后下一帧另一个窗口自动反映（Spike 2.3 已用 headless 验证共享状态与尺寸记忆；真实桌面第二窗口与 native_view 组合仍是未完全验证项，见 §9）。
- `on_close` 回调：取消扫描 → 停止第二预览（`PreviewState` 停止并释放文件占用）→ 销毁第二 `MpvSlot`（§4）→ 保存 `duplicatePreviewRatio` 与 `dialogSizes["duplicateVideos"]` → 清空 `AppState.duplicate` 并清掉窗口打开标记。**结果处理顺序**：窗口关闭/销毁完成后再由主状态处理 `DuplicateDialogResult`（Reveal 或确认移出），确保 mpv 已释放文件句柄，随后移出不会因占用失败。
- 弹窗与第二窗口不同：其余弹窗仍按主窗口内模态层/对话框实现；仅查重窗口使用第二个 OS 窗口以容纳独立播放器与预览栏（旧版 `DuplicateVideosDialog` 是独立 `Window`）。
- headless 测试：`App::headless_runtime` 挂共享窗口，`Runtime::with_window("duplicates", ..)`、`shared_window_keys()`、`request_close_window` 驱动；第二窗口的 `native_view` 不实际创建原生 HWND 时，预览仍返回 `NativeViewDraw` 布局（`Runtime::native_views`）。

---

## 4. 播放状态机与 `native_view` 所有权

### 4.1 句柄与所有权

- **每个预览实例一个 `MpvSlot`**：主预览 `AppState.preview.video.mpv_slot`，查重窗口 `duplicate.preview.video.mpv_slot`。`MpvSlot` 字段声明顺序必须为：
  ```rust
  pub struct MpvSlot {
      mpv: Option<MpvPlayer>,       // 1) mpv_handle + 事件线程 + 命令通道
      hwnd: Option<OwnedChildHwnd>, // 2) 应用在容器 HWND 内创建的子窗口（FrameShelfMpvHost）
      slot: NativeView,             // 3) Rune native_view 宿主槽（Clone 句柄）
  }
  ```
  这样普通 Drop 与显式销毁都遵循 `mpv_terminate_destroy` → `DestroyWindow(child HWND)` → 释放 `NativeView` 槽的顺序（mpv spike §5 已验证的字段声明顺序）。`MpvSlot` 只由 `frameshelf-ui` 的状态持有；`MpvPlayer` 内部持有 `mpv_handle`、事件线程 `JoinHandle`、命令发送端与观察属性表，不暴露裸指针给视图。
- **`NativeView` 槽**：`NativeView::new()` 创建（`Clone`、不依赖窗口）；`El::native_view(&slot)` 挂载后 Rune 把它挂到活动窗口并同步容器位置/裁剪/圆角/透明度/遮挡；`NativeView::window_handle()` 返回容器 HWND，仅在**同线程且窗口存活/已挂载**时可用（`in_window()`）。容器是双层 HWND（clip + container），Rune 在容器 `WM_SIZE` 时自动把所有直接子 HWND 调整到容器客户区；因此应用只需创建自己的子 HWND 并交给 mpv，无需手动 resize（mpv spike §3.1）。
- **容器与子 HWND 的创建时机**：`NativeView` 槽可在 `PreviewState` 创建时（应用启动/窗口打开时）就存在；应用子 HWND 在第一次需要播放视频时创建（或在 `native_view` 首次进入窗口并 `window_handle()` 可用时创建），窗口类 `FrameShelfMpvHost`，通过 `CreateWindowEx` 作为容器子窗口；把该子 HWND 十进制字符串作为 `wid` 在 `mpv_initialize` 前设置。若首帧尚未拿到 `window_handle()`，播放动作进入“等待宿主就绪”的瞬态，下一帧/布局回调重试（`window_handle()` 在未 `in_window` 时返回 `Unavailable`）。为降低首次播放延迟，也可以在首次显示视频槽时创建子 HWND（空宿主窗口默认深色背景），mpv 仍保持懒创建（选中视频不创建）。具体“槽始终挂载仅隐藏 vs 仅 `show_video` 时挂载”见 §9 待确认；建议视图在 `show_video=true` 时渲染 `.native_view(&slot)`，`show_video=false` 时不渲染（Rune unmount 只隐藏并 park 容器，槽与子 HWND 保留可复用；**但务必先确保 mpv 已 stop/无播放，否则视频会继续在隐藏宿主中播放**）。
- **主预览生命周期**：
  - 选中视频：只加载封面缩略图/元数据时长/标记；不创建 mpv、不创建/不初始化子 HWND（若之前创建过则保留隐藏）。
  - 第一次点击播放：`show_video=true` → 确保子 HWND + `MpvPlayer`（`mpv_create` → 设置选项基线 + `wid` → `mpv_initialize` → 设 `volume`/`mute`/`speed`）→ 获取 playback lease → `loadfile <path> replace` → 开始播放。
  - 暂停/恢复：`mpv_set_property("pause", flag)`；暂停不释放 lease、不卸载文件。
  - 停止：发 `stop`（mpv 保持 idle；`path/time-pos` 不可读、文件句柄释放；句柄与 HWND 保留）→ 释放 lease → `show_video=false`、清视频消息、恢复封面缩略图、重置进度/时间与 `CanAddMarker`、重设 `applied_playback_rate=None`；`pending_seek=-1`。
  - 切换选中：取消图片/封面/标记加载；停止并卸载当前文件、释放 lease；重置 `show_video=false`、清空图/动图帧、清标记；再为新选中加载（与旧版 `Show` 的 ResetPlayback 语义一致；播放中的视频被切换会自动停止）。同一媒体身份（id+stored_path）只替换记录引用不重启。
  - 播放结束（EOF）：基线 `keep-open=no` + `idle=yes` 使 mpv 自动卸载文件回到 idle；事件 `eof-reached`/`end-file reason=EOF` → 释放 lease、`is_playing=false`；界面保留视频视图（旧版行为 `ShowVideo` 保持 true）；再次点击播放时因文件已卸载重新 `loadfile` 从头开始。
  - 播放错误：`END_FILE` 错误码/错误事件 → 释放 lease、`is_playing=false`、`message="播放出错，无法显示此视频。"`（旧版 `OnPlayerEncounteredError` 语义，不自动回封面）。
  - 关闭库/应用退出：主预览 `stop` 并最终销毁 mpv/释放槽（退出路径显式 `shutdown_all`，不依赖 `Drop` 顺序兜底）。
- **查重窗口的第二预览**：窗口打开时创建独立的 `PreviewState`（`marker_editing_enabled=false`、自动播放动图相同规则）和独立 `MpvSlot`；选中行只显示封面（mpv 懒创建）；点击播放/切行规则同主预览；**窗口关闭时销毁第二 mpv_handle 与子 HWND 并释放文件句柄**（`mpv_terminate_destroy` → `DestroyWindow` → 卸载 `native_view` → Drop 槽；spike 验证销毁一个播放器不影响另一个）。

### 4.2 状态机（视频预览）

```text
                    ┌──────────── 选中图片/无媒体 ─────────────┐
                    │ Image: Loading → Ready / Failed           │
                    │ Animation: Playing ⇄ Paused → Finished    │
                    ▼                                           │
 选中视频（新身份）→ VideoCover ──点击播放──► VideoStarting ──FILE_LOADED──► VideoPlaying
        ▲               ▲                        │  │                            │  ▲
        │               │                        │  └─(失败/END_FILE error)─► VideoError
        │               │                        ▼                               │
        │            停止(stop)◄──────────── VideoPaused ◄──点击播放(pause)────┤
        │               │                        │                               │
        │               │                        └──EOF / 错误 / 切换───────────┘
        │               │                                   │
        │               └────────────── 切换选中 / 关闭库 ──┴──► (重置到新选中 / NoMedia)
        └─ 停止后再次点击播放：loadfile 重新从头开始（回到 VideoStarting）
```

| 状态/事件 | 进入条件与动作 | 占用 lease | mpv 状态 |
| --- | --- | --- | --- |
| `VideoCover` | 选中视频但未点击播放；加载元数据时长、封面的缩略图、标记表；`show_video=false`、`loaded=false` | 无 | 未创建或 idle（无文件） |
| `VideoStarting` | 点击播放/标记跳转触发：`show_video=true`、清封面显示；必要时创建子 HWND/mpv 并初始化；获取 lease；`loadfile <path> replace`；应用 `speed`/`volume`/`mute`；开始播放并记录 `started=true` | 持有 | 加载中/播放开始 |
| `VideoPlaying` | `FILE_LOADED`/属性 `pause=false`、`eof-reached=false`；`is_playing=true`；进度更新节流（~100–250 ms） | 持有 | 播放中（`pause=false`） |
| `VideoPaused` | 用户点暂停或 `pause=true`；`is_playing=false`；文件仍加载，封面不显示 | **仍持有** | `pause=true`，文件句柄占用 |
| EOF 结束 | `keep-open=no` 自动卸载；释放 lease；`is_playing=false`；`Video` 视图保留；`loaded=false` | 已释放 | idle，`path` 不可读 |
| 出错 | 释放 lease；`is_playing=false`；`message` 提示 | 已释放 | 卸载/空闲 |
| 停止 | 发 `stop` 卸载文件；释放 lease；`show_video=false`；恢复封面（重取缩略图）；重置进度/时间/`pending_seek`/`applied_rate` | 已释放 | 句柄与窗口保留，idle |
| 切换选中 | 取消加载 token → 停止当前（若加载中/已加载）→ 释放 lease → 清图/动图/标记 → `show_video=false` → 按新记录进入 `VideoCover`/图片/无媒体 | 释放 | stop/unload；句柄保留 |
| 销毁（查重关窗/退出） | 取消任务 → 事件线程执行 `mpv_terminate_destroy`（阻塞至核心/线程/文件释放）→ 等待事件线程退出 → `DestroyWindow` 子 HWND → 卸载并 drop `NativeView` 槽 → 清槽；保存设置 | 释放 | 句柄销毁 |

**事件/命令模型**：每个 `MpvPlayer` 在 `frameshelf-media::mpv` 内持有专用事件线程循环 `mpv_wait_event`，初始化前后用 `mpv_observe_property` 观察 `time-pos`、`duration`、`pause`、`eof-reached`、`core-idle`、`paused-for-cache`、`track-list`、`video-out-params`；事件（含 `START_FILE`/`END_FILE`/`FILE_LOADED`/`SEEK`/`PLAYBACK_RESTART`）转成内部消息（`PlayerEvent::{Loaded, TimePos(f64), Duration(f64), Pause(bool), Eof(bool), CoreIdle(bool), Buffering(bool), TrackList, VideoOutParams{..}, EndFile{reason, error}, Shutdown}`）通过通道发给 UI；UI 在 `poll` 中排空（或经 `AppHandle::update` 回投）并更新 `AppState`/`Live`。`END_FILE` 的 error 映射为界面错误提示。**同一 `mpv_handle` 的所有调用串行化到事件线程**：UI 通过命令通道发送 `LoadFile/Stop/SetPause/SeekAbsoluteExact/SetSpeed/SetVolume/SetMute/Destroy`；事件线程在 `mpv_wait_event` 与命令处理之间循环（事件等待需可被命令/销毁唤醒；具体用短超时轮询或 `client.h` 的唤醒机制在 Phase 1 核对，且 `mpv_terminate_destroy` 必须由事件线程自己调用，不能与其它的 `mpv_*` 调用并发——mpv spike §5 明确警告）。
- **选项基线**（mpv spike §4，实施时固定并回读校验）：`vo=gpu-next`、`gpu-api=d3d11`、`hwdec=auto-safe`、`wid=<子 HWND 十进制>`、`osc=no`、`osd-level=0`、`input-default-bindings=no`、`input-vo-keyboard=no`、`input-cursor=no`、`config=no`、`terminal=no`、`input-terminal=no`、`audio-pitch-correction=yes`、`volume-max=100`（初始音量 80）、`cache=yes`、`cache-secs=3`、`demuxer-readahead-secs=3`、`demuxer-max-bytes=64MiB`、`keep-open=no`、`idle=yes`。
- **控制映射**：播放/暂停 `pause`；停止 `stop`；精确跳转 `seek <秒> absolute+exact`（拖动中可先用 keyframe seek 预览）；音量 `volume`（0–100）、静音 `mute`；倍速 `speed`（0.5–2.0，`audio-pitch-correction=yes` 由 scaletempo2 保音调）；`loadfile <path> replace`；销毁 `mpv_terminate_destroy`。每次 `loadfile` 或首次播放应用当前 `speed`/`volume`/`mute`（spike 实测 `speed` 0.5–2 属性回读与 `scaletempo2` 日志；`af` 属性回读为空不能作为依据）。
- **键盘路由**：只有 `show_video_view`（视频已进入播放模式）且浏览区/预览区聚焦时，←/→ ±5s、↑/↓ 音量 ±5（调高自动取消静音）、`[`/`]` 倍速上下档；输入框/滑块/下拉框聚焦时不抢键；旧版滑块 `Focusable=False` 的历史问题在 Rune 用区域级 `.on_key` + `tx.text_focused()`/焦点检查规避；滑块用 `El::on_step`（spike 2.6 验证方向键只改滑块值且焦点留在滑块）。

### 4.3 `native_view` 几何、遮挡与焦点

- `El::native_view(&slot)` 必须放在预览区布局内；Rune 同步容器矩形随布局/窗口缩放/DPI 变化（mpv spike 实测缩放后视频跟随、DPI 144 稳定）；子 HWND 由 Rune 自动 resize。
- **airspace**：经典 Win32 子 HWND 始终在 Rune GPU 画布之上；控制条/标题/标记条/状态一律放在视频矩形**之外**；需要覆盖视频的 Rune UI（下拉倍速/弹出菜单）用 `El::anchored`/popover/`Tx::popup_menu`（Rune 用 occluders + `SetWindowRgn` 在宿主上挖洞，spike 已验证下拉框和原生菜单可覆盖视频）；模态时 Rune 隐藏宿主槽的行为尚未实机验证（§9）。
- **焦点**：mpv 侧关闭了所有输入/OSC/鼠标光标，点击视频区域落在应用子 HWND（默认 `DefWindowProc`），Rune 的 `NativeView` 文档说明占用槽参与 Tab 顺序并在进入时把焦点交给宿主子树；实际“点击视频后快捷键是否仍归预览区”需 Phase 4 实机确认（§9）。可在需要时由 platform-win 拦截子窗口点击并通知 Rune 请求焦点（作为备选）。
- **视频矩形与坐标**：Rune 逻辑点布局，Windows 后端物理像素同步 HWND；测试/脚本注意 DPI 感知（mpv spike §7）。

### 4.4 销毁顺序（必须固定）

查重窗口关闭、资源库关闭、应用退出、切换预览实例时必须执行：

1. 取消该预览的所有 UI 加载/标记/扫描任务并停止动画；
2. 向播放器事件线程发送 `Destroy`（若事件线程阻塞在等待中则唤醒），**事件线程自己**调用 `mpv_terminate_destroy`（阻塞直到核心完全销毁、线程退出、文件句柄释放；不能与同一句柄的其他调用并发），然后退出线程；
3. UI/关闭路径等待事件线程退出（保证文件已释放，再继续移出/重命名等文件操作）；
4. `DestroyWindow(子 HWND)`（必须在父容器/槽释放前）；子 HWND 的所有权在 `MpvSlot.hwnd`；
5. 视图不再渲染 `.native_view(&slot)`（unmount 仅隐藏/停放到 parking 窗口），随后 drop/清空 `NativeView` 槽（最后一个克隆 drop 时销毁容器）；
6. 释放 `PlaybackLease`、清空 `MpvSlot`，释放缩略图/图片帧缓冲。

普通退出由 `AppState` 的显式 `shutdown()`/`Drop` 触发（`AppState::Drop` 调 `shutdown_all` 在 mpv spike 已验证但未单独覆盖 X 按钮路径，Phase 4 需实测）；由于 `MpvSlot` 字段顺序为 `mpv → hwnd → slot`，即使忘调用显式清理也能保持安全顺序，但**事件线程 join 与文件释放不能只依赖 Drop**，文件操作前必须显式等待。`mpv_destroy` 仅用于初始化失败时销毁未初始化句柄。

---

## 5. 缩略图与图片管线

### 5.1 浏览网格虚拟化与请求调度（`rune-ui` spike §2.2，计划 §2.4）

- **虚拟行结构**：`browse.items` 按 `items_per_row` 分行，行数 `ceil(len/cols)`；使用 `El::virtual_rows(count, estimated_row_height, key, build)` + `.growth(GrowthSpec::default())` + 外层 `.scroll(ScrollSpec{..})`；或评估 `El::virtual_grid`/`virtual_grid_cols`（固定 revision 新发现，尚未在真实 spike 验证）；每行用 `El::equal_columns(cols)` 放卡片；行高 `pitch = thumbnail_h + 52 + 12`，`estimated_row_height` 必须与实际行高完全一致（把 12 间距计入行高/底部 padding），否则滚动偏移与缩放锚点漂移（spike 坑 4）。
- **overscan**：默认 `virtual_rows` overscan 2.0 约挂 5 个视口，10 列时可超过 LRU 300；用 `.virtual_overscan(0.5, 0.25)` 收到约 2 个视口（spike 实测 5 列时挂载 25→40 张卡、行 5–8 行、元素树 <300）。
- **可见行请求**：`.on_visible_rows(|s, rows| { s.on_visible_rows(rows, cols); false })`：只为可见范围 `start*cols..end*cols` 的条目发缩略图请求，丢弃已滚出范围的 pending 请求（仅更新 token 表，返回 `false` 表示簿记不触发视图重建；spike 验证）。不在视图函数外对全量列表生成缩略图；列表滚动不触发额外提交（`El::on_scroll_offset` 只写非响应式探针）。
- **行/卡 key 与缩放**：行 key `grid-row-{cols}-{row}`，设 `.virtual_rows_version(cols)`，列数变化时整表按新列重建 key；卡片 key `card-{media_id}`、缩略图 `thumb-{media_id}`。Ctrl+滚轮在 `browse-grid-scroll` 的 `.on_wheel` 中处理（`mods.ctrl || mods.cmd`）：向上放大（列数 -1）向下缩小（+1），夹 2..=10；用旧偏移与旧 pitch 求顶部条目索引 `floor(offset/old_pitch)*old_cols`，更新列数后 `Tx::scroll_to_instant("browse-grid-scroll", 0, (top_item/new_cols)*new_pitch)`，使顶部条目回到首行（spike 验证）；普通滚轮返回 false 交 Rune 滚动（旧版一滚一行；Rune 侧滚动步长若默认不同，Phase 3 用 `on_wheel` 换算整行或 `ScrollSpec` 调整，见 §9）。
- **请求流程**：`on_visible_rows` 中为未缓存、非缺失、未在途的条目分配单调递增 `token`，更新 `thumbnails.pending[media_id] = Some(token)`，通过缩略图作业通道发请求（`(media_key, token, library_generation, cancel_flag)`）；后台任务负责获取/生成库内缓存文件并解码为 RGBA，回传 `(media_id, token, width, height, rgba)`；UI 在 `poll` 或 `AppHandle::update_if` 中校验 `pending[media_id] == Some(token)` 且条目仍存在/资源库 generation 匹配且库 token 未取消，才接受；否则丢弃（`stale_dropped` 计数）。滚出范围/释放卡片时清除 pending 并取消在途（旧 `BrowseViewModel.ReleaseThumbnail` 行为）；失败记入 `without_thumbnail`（key 与旧版 `ThumbnailLoader.BuildKey`: `"{location_kind}:{id}:{stored_path}"`）防止重复请求，资源库切换/刷新清空。
- **生成流水线不变**（`docs/ARCHITECTURE.md` §5.2、`DATA_COMPATIBILITY.md` §1.2、shell spike、image-preview spike）：
  1. 缓存路径 `<library>/.frameshelf/thumbnails/<media.id>.jpg`；缓存新鲜判定：媒体文件存在、缩略图存在且 `media_modified - thumbnail_modified <= 1s`；媒体缺失直接返回 None；命中后台 `touch` 文件访问时间（每分钟最多写一次）。
  2. 未命中：全局串行 gate + 播放占用等待/二次检查（§2.5）→ Windows Shell **常驻单 STA 工作线程**（`IShellItemImageFactory`，`SIIGBF_THUMBNAILONLY`，30s 调用方超时；保留旧版两遍策略：先缓存专用失败后不带 THUMBNAILONLY 且排除宽==高图标；shell spike 的单遍与 alpha 实测结论：直通 alpha 原样保留、全 0 alpha 才强制不透明、BGRA→RGBA、失败与无缩略图用 `WTS_E_FAILEDEXTRACTION` 区分）→ 视频用 ffmpeg 截帧（`-ss 1` 失败 `-ss 0`，480 框，`-f image2 -update 1` 写临时文件）→ 图片用 skia-safe 缩放 480 框内（白底不透明 JPEG）→ 失败占位；生成结果 JPEG（质量 85），写临时 `<id>.<guid>.tmp` 后原子改名。
  3. 缓存上限：`settings.thumbnailCacheLimitBytes`（默认 1 GiB，0 不限，负数回退默认）；目录大小内存累计、打开资源库/生成后/命中后后台检查；超出时按 `LastAccessUtc` 升序删除 `.jpg` 直到 ≤ 90%，IO 错误保留；仅统计顶层 `.jpg`。
  4. 解码与上传：缩略图服务以文件路径/JPEG 字节交接；UI 侧解码为 RGBA（直通 alpha，straight alpha 需确认 Rune `Pixels` 期望格式，见 §9）后构造 `Pixels`。旧版 `ThumbnailLoader` 有 4 路并发解码与约 300 张 LRU；新实现把“显示层缓存”放 `AppState.thumbnails`，解码/生成并发受控（解码 ≤4，生成全局串行 1）。
- **UI 显示缓存与 LRU（`AppState.thumbnails`）**：
  - `entries: LruMap<MediaKey, ThumbEntry { pixels: Pixels, revision: u64, last_used: u64 }>`，容量 300；命中/可见时 `touch`；插入超出时淘汰最久未用**且当前不可见/未被挂载卡片引用**的项（保证 overscan 下可见卡片不被立即逐出；缓存只存 `Pixels` 句柄，`Pixels` 内部 `Arc`/Clone 廉价，spike 实测）；
  - `pending: HashMap<MediaKey, u64>`（token）；`without_thumbnail: HashSet<MediaKey>`；`next_token: u64`；
  - 缩略图数据按 `MediaKey`（`location_kind:id:stored_path`）索引；同一个 key 被主窗口与查重窗口共用时可直接命中（见 §9 待确认全局/各自 LRU）。
- **`Pixels::replace` 不存在的更新策略**：固定 revision 只有 `Pixels::from_rgba(w,h,Vec<u8>)`、`from_rgba_gpu_only`、`from_shared(w,h,Arc<[u8]>)`、`new()` 等构造入口，没有 `replace`（`RUNE_API_NOTES` §2.10）。策略：
  1. 后台产出 RGBA 后构造新的 `Pixels`（优先 `from_rgba` 零拷贝接管 `Vec<u8>`；多帧/复用场景评估 `from_shared(Arc<[u8]>)` 避免复制；`from_rgba_gpu_only` / `ImageCache::rgba_into` 为未验证的 GPU 重载选项）；
  2. 接受结果时替换缓存条目并递增该项 `revision`（`ThumbEntry.pixels = new_pixels`）；
  3. 卡片/缩略图元素用 `memo`/`region_with` 按 `(media_id, revision)`（或卡片所在行版本）重建该卡片内的像素绑定 `.pixels_fit(&pixels, SurfaceFit::Fill)`；旧 `Pixels` 句柄随替换 drop（挂载中的元素持有克隆时在其重建后释放）；
  4. **批处理提交**：`poll` 每帧批量回收后台结果，但限制 UI 可见提交频率（例如每 N ms 一次或每帧最多提交一批，合并同一帧多个结果），避免 spike 中“每帧任一结果返回 true → 整树重建”的 debug 警告；只有缩略图可见内容变化才 `poll` 返回 true；
  5. 取消/滚动刷新后旧 token 结果不得替换新条目（token 校验），缺失条目不得显示缩略图（`is_missing` 置位时清缩略图引用与 pending）。

### 5.2 静态图预览（`image-preview` spike、`PreviewViewModel.cs:1361-1433,1860-1933`）

- 后台 skia-safe 解码（不能 UI 线程解码）：按面板尺寸计算上限（旧版 `clamp(longest_side*4, 512, 4096)`；解码前按 2 的幂采样 `get_scaled_dimensions(1/s)`，必要时再双线性缩放到长边上限；上限由面板像素决定，spike 实测 `big.jpg` 长边 4096 峰值 ~232 MiB，应传更小上限）。统一输出 RGBA8 直通 alpha（解码 premul，缩放到最后 `unpremultiply`），按 `codec.origin()` 在解码阶段完成 8 种 EXIF 方向变换并交换宽高（spike 实测 54–60 ms @1024 vs 380 ms @4096）。
- 动图格式判定：`MediaFormats::SupportsAnimation`（gif/webp/png/avif）先尝试动图；**WebP 当前 skia-safe 默认预编译无解码器**，APNG/AVIF 也未验证，Phase 1 必须另选 WebP 方案并补测试（§9）。只有一帧则走静态图路径。
- 显示：解码完成后写入 `image.pixels`（`Tracked`/版本失效）；视图用圆角裁剪容器绘制 `Pixels`；`zoom`/`offset` 用 `Live<f32>`/`Live<[f32;2]>`，`El::live_scale`/`live_offset`（或 Skia 绘制变换）即时更新，不重建整树；滚轮缩放最多 8 倍适应；拖动平移用 `El::on_drag` + `tx.live_only()`；双击在适应与原始尺寸（`1/fit` 夹 1..8）间切换并复位；`ClampOffsets` 按显示尺寸×fit×zoom 与视口夹取；缩略图封面（`is_thumbnail=true`）禁止缩放平移。
- 切换选中/关闭时取消解码任务、drop 旧 `Pixels` 与帧（旧版 `ClearImage`/`Dispose` 语义）；错误显示“无法解码此图片。”；文件不存在显示“文件不存在。”。

### 5.3 动图解码与限额（`image-preview` spike §3.3、`AnimatedImageLoader.cs`、`AnimatedImage.cs`）

- 后台 `skia-safe` 用 `Codec::from_data_with_decoders` 整文件解码（`from_stream` 对 GIF 在 0.159 有解析 bug，spike §3.1）；显式合成状态机：`canvas` 全透明 preml RGBA，每帧前应用上一帧 disposal（Keep / RestoreBGColor 清透明 / RestorePrevious 恢复快照），`work = canvas.clone()`，按 `FrameInfo` `rect/blend/required_frame` 与 `prior_frame`（`[required_frame, i)` 中最后一个 disposal != RestorePrevious 的帧，NO_FRAME 时取 i-1）解码，再缩放/preunmul/origin 存为完整帧；结果用 ffmpeg 参考帧逐像素对拍一致（含 transparent disposal 混合）。
- 限额（复刻旧版常量）：保留帧数 `kept = min(frameCount, frameInfoCount, 300)`（超出仅保留前 300 帧）；长边上限 `max_edge = min(用户 max_edge, 2048)`（旧版传面板尺寸；新实现按面板尺寸/物理像素取更小上限以减少内存，§9）；内存预算 256 MB：`while scale > 0.02 && round(w*scale)*round(h*scale)*kept*4 > 256 MiB { scale *= 0.75 }`，缩到 0.02 仍超预算则保留该尺寸并标记（旧版不截断帧；Phase 1 可评估更严格策略）；帧时长 `<20ms → 100ms`、`>60000ms → 60000ms`；循环：`repetition_count=None`（无限）→ 一直播，`Some(n)` → 播放 `n+1` 次；有限播放完停在最后一帧。
- 播放控制：选中即自动播放（restart=true）；暂停保留位置，继续从暂停处（`PlayAnimation(restart=false)`；若已播完则从头重播）；标题栏切换按钮文案“暂停动图/播放动图”；帧定时器 delay = 下一帧开始时间 - 当前周期内位置，夹 [10 ms, 1 s]（`MinAnimationDelay=10ms`、`MaxAnimationDelay=1s`）；计时用逻辑时钟/单调时钟，headless 下可用虚拟时钟。

### 5.4 动图帧切换与 `Pixels`

- 后台/服务解码完整个帧表并放入 `PreviewState.animation`（持有解码后的 RGBA 缓冲；建议 `Vec<Arc<[u8]>>` 或预生成 `Pixels` 列表，具体按内存实测决定）。
- 帧切换不重建整棵树：在 `AppState::poll` 中根据当前 `frame_index` 与 `elapsed` 计算是否换帧；到达下一帧时替换 `animation.visible_frame`（`Tracked<Option<Pixels>>` 或递增 `animation.frame_revision` + `region_with("preview-frame", revision, ...)`），并用 `tx.wake_after(剩余帧时长)` 调度下一次；只让帧元素所在 `region` 重绑新的 `Pixels` 句柄/重绘，不重跑主窗口 `view`（避免每帧重建视图；计划 §2.3 与 spike 画像）。
- 每帧 `Pixels` 优先从 `Arc<[u8]>` 用 `from_shared` 构造（不复制像素），或按需构造并缓存到当前帧，循环播放时复用已上传 `Pixels`；切换选中/关闭/出错时停止计时并释放全部帧与 `Pixels`；暂停只停 `wake_after` 计时，不释放帧。
- 内存注意：旧版 300 帧/256 MB 预算只计解码 RGBA 字节，不含 `Pixels`/GPU 纹理副本；`big_anim.gif` 解码 180 MiB 时进程峰值约 236 MiB，加上 Pixels 可能接近 2 倍（spike §8）。不得在 UI 线程解码；解码耗时（2048²×20 帧约 1.1 s）放后台任务，切走时取消并丢弃结果。Phase 1 需要把 Pixels/纹理纳入预算或降低预览目标尺寸（§9）。

---

## 6. 拖放与延迟轮次

（来源：`docs/spikes/drag-drop.md`、`BrowseDropRules.cs`、`BrowseView.xaml.cs:247-325`、`docs/ARCHITECTURE.md` §3.4）

### 6.1 浏览区投放

- 投放区域放在浏览网格滚动视口上（key `drop-zone`）：`.accepts_drag(|s, paths| s.has_library && !browse_drop_rules::accepted_paths(paths).is_empty())`、`.on_drop_files(...)`、`.on_drop_hover(|s, over, _| ...)`、`.on_drop_rejected(..)`/`.on_drop_rejected_hover(..)`（注册拒绝回调后元素会拦截不接受拖放，不再向下透传；混合拖放仍需在 `on_drop_files` 内再过滤）。`El::on_drop_files` 目标元素不接收指针事件，覆盖层作为其绝对定位子元素（`absolute(0,0).w_full().h_full()`）；`on_drop_hover` true 显示蓝色高亮覆盖层（显示拖入数量与首选文件名，并提示“松开后在导入窗口中选择复制、剪切或仅引用”+ 默认目标文件夹），拒绝时显示红色覆盖层；不需要旧版 WPF 的“延迟 150 ms 收起”（那是 WPF 按卡片触发 DragLeave/DragEnter 的修补；Rune 单一投放区只根据 `on_drop_hover` 维护状态，若实机在卡片间移动仍闪烁再评估延迟）。
- 过滤规则放 `frameshelf-core::rules::browse_drop`（`BrowseDropRules` 语义 1:1）：每条路径 trim 去空；按大小写不敏感去重**保留首次出现**且去重发生在可导入判断之前（被拒路径的后续大小写重复也跳过）；接受条件：存在目录（其内容之后由扫描器递归筛选）或存在文件且 `MediaFormats::GetKind` 非空（图片 12 种 + 视频 14 种，大小写不敏感：`jpg/jpeg/jfif/png/gif/bmp/webp/tif/tiff/avif/heic/heif`、`mp4/m4v/mkv/avi/mov/wmv/flv/webm/mpg/mpeg/ts/m2ts/3gp/ogv`）；不存在/无权限/IO 错误一律不可导入不抛异常；`.frameshelf` 不进入扫描。
- `on_drop_hover(true)` 时可用 `Tx::drag_paths()` 计算预览数量/默认目标；`on_drop_files` 只做过滤与簿记，**立即返回**：
  - 记录 `deferred.drop = Some(PendingImport { accepted, rejected_count, armed_at: tx.clock(), due_at: armed_at + 1ms })`；调用 `tx.wake_after_key(IMPORT_WAKE_KEY, Duration::from_millis(1))`；不扫描目录、不碰窗口、不打开导入弹窗。
  - 原因：Windows OLE `IDropTarget::Drop` 本身只入队后返回，但回调发生在 `flush_files` 帧；`AppSpec::poll` 在非 `live_only` handler 后**同帧**还会跑最多 4 轮 follow-up poll，`Tx::request_poll()` 也是同帧再 poll 而非下一轮消息循环；若 poll 见到 pending 就立刻提窗，仍可能发生在来源窗口 `DoDragDrop` 栈结束前，导致来源窗口压在导入窗口上方（drag-drop spike §4.3 实测与结论）。
- **延迟轮次执行**（`AppState::poll`）：
  ```text
  now = tx.clock()
  if let Some(d) = deferred.drop and now >= d.due_at:
      取出 d 并清空（只执行一次）
      bring_main_window_to_front()   // 先提窗
      open_import_dialog(initial_sources = d.accepted) // 再开导入弹窗/窗口，来源已填入
  ```
  `now == armed_at < due_at` 时同帧 follow-up poll 被跳过；`wake_after_key(IMPORT_WAKE_KEY, 1ms)` 让宿主在约 1 ms 后调度下一帧；headless 测试断言投放帧未扫描/未开窗、下一帧只执行一次且后续帧不重复（spike 测试已覆盖）。其他延迟任务（拖放后的扫描、滚动停止后动作等）复用 `due_at + wake_after_key` 模式，不用 `request_poll`。
- **提窗顺序**（旧版 `WindowActivation.BringToFront`）：先用 Rune `WindowHandle`（`show` → `set_always_on_top(true)` → `set_always_on_top(false)` → `focus` → `raise`；注意 `raise()` 单独只是 `SetWindowPos(HWND_TOP, SWP_NOACTIVATE)` 不激活），再经 `with_raw_handle` 取 HWND 走 Win32 兜底（最小化先 `ShowWindow(SW_RESTORE)`，`SetWindowPos(HWND_TOPMOST)`→`SetWindowPos(HWND_NOTOPMOST)`，`SetForegroundWindow`，若未成功则 `AttachThreadInput` + `BringWindowToTop` + 再 `SetForegroundWindow` 后解除 attach）；实测 Rune API 单独已足够，保留 Win32 兜底与日志（drag-drop spike §5.3 三种模式均成功）。主窗口 `WindowHandle` 在 `App::on_ready` 捕获保存到 `RuntimeMeta`。
- **打开导入弹窗**：沿用旧版流程——拖入路径作为 `initial_sources` 加入导入弹窗来源列表（文件与文件夹一视同仁，不拆分文件夹）；导入窗口显示后，候选枚举在后台执行（`IImportService.EnumerateCandidatesAsync` 语义，取消/替换见 §2.3），**不要把递归扫描放在 Drop 回调或 poll 的 UI 线程**（drag-drop spike 的 UI 线程扫描只是小目录演示，§6.5 明确大目录应移后台）。导入方式默认真复制、剪切需主动选择并二次确认、引用保留原位；目标文件夹取文件夹树当前库内文件夹（否则根目录，外部引用分组 fallback 根）；导入按钮/拖放补充“默认目标文件夹：…”提示。导入成功后主状态刷新文件夹树/标签/浏览/时长索引范围（`ReloadAllAsync` + `ApplyMetadataIndexingScope`），状态栏显示结果摘要。
- 资源库未打开：`accepts_drag` 整次拒绝并显示拒绝覆盖层，不触发 `on_drop_files`；`is_busy` 时拖放进入状态栏提示“上一个操作还在进行，请稍后再把文件拖进来。”不打开弹窗。

### 6.2 其他系统拖放/文件对话框

- 文件/文件夹选择：`Tx::open_files` / `Tx::open_folders` / `Tx::open_folder`（需要 `native-file-dialog` feature；文件夹多选用 `open_folders`）；`Tx::open_path` 默认程序打开（先 `File::exists` 检查旧版语义，缺失标 `is_missing` 并报错）；`Tx::reveal_path` 定位；`Tx::popup_menu` 右键菜单（id 全局唯一）；这些都为非阻塞或帧末执行，不阻塞 UI。
- 真实 Explorer 拖放、UIPI 同完整性级别、原生菜单显示等人工验证步骤见 drag-drop spike §7；Phase 4 回归。

---

## 7. 旧实现映射表

说明：`UI` = 状态/交互逻辑迁入 `frameshelf-ui`；`规则` = 纯函数可直接下沉 `frameshelf-core::rules`；`核心服务` = `frameshelf-core::services`；`存储` = `frameshelf-core::store`；`媒体` = `frameshelf-media`；`平台` = `frameshelf-platform-win`。接口文件随对应实现合并列出。

### 7.1 ViewModels（35 个文件：11 个主 ViewModel、15 个子/行 ViewModel、6 个规则文件、3 个选项类型文件）

| legacy 文件 / 类 | 新 crate / 模块 | 类型 | 说明 |
| --- | --- | --- | --- |
| `MainViewModel.cs` | `frameshelf-ui::app_state`（`AppState`/`library`/`progress`/`deferred`）+ `views` 编排；文件操作调用 `core::services::{library,import,organizer}` | UI 状态迁移 + 核心服务 | 资源库生命周期、忙碌互斥、状态栏、进度合并、时长索引范围、拖放/导入/重命名/移动/移出/查重编排、定位到浏览区 |
| `BrowseViewModel.cs` | `frameshelf-ui::app_state::browse` + `views::browse`；查询/排序/随机洗牌在 `core::store` | UI 状态迁移 + 存储查询 | 筛选/排序/防抖、选择锚点、虚拟行/缩放/滚动锚点、缩略图请求、缺失检查 |
| `PreviewViewModel.cs` | `frameshelf-ui::app_state::preview` + `views::preview`；播放器在 `frameshelf-media::mpv`；图片/动图在 `frameshelf-media::image` | UI 状态机 + 媒体 | 图片/动图/视频状态机、标记、倍速/音量/跳转、播放占用 |
| `DetailViewModel.cs` | `frameshelf-ui::app_state::detail` + `views::detail`；元数据读取 `core::services::metadata_reader` + `frameshelf-media::mediainfo` | UI 状态迁移 | 单选元数据加载/提取、评分与标签批量编辑、评分备注、定位文件夹 |
| `FolderTreeViewModel.cs` | `frameshelf-ui::app_state::folder_tree` + `views::folder_tree` | UI 状态迁移 | 树构建/排序模式/手动顺序/展开保持/选中与 reveal 请求 |
| `FolderNodeViewModel.cs` | `frameshelf-core::models`（树节点数据）+ `frameshelf-ui::app_state::folder_tree`（展开/选中集合） | 规则/模型 + UI | `RecursiveCount` 纯计算；ObservableProperty 不再需要 |
| `FolderSortOption.cs` | `frameshelf-core::models`（`FolderSortMode`）+ `frameshelf-ui`（显示标签表） | 纯模型/UI 常量 | 两个固定选项 |
| `FolderTreeRules.cs` | `frameshelf-core::rules::folder_tree` | 纯规则（直接下沉） | `PinFirst/RenameInOrder/RemoveFromOrder/OrderTopLevel/SortAllChildren/ExpandAncestors/IsTopLevelLibraryFolder`，自然排序经 trait 注入 |
| `TagManagerViewModel.cs` | `frameshelf-ui::app_state::tag_manager` + `views::tag_manager` + `core::store` 标签写操作 | UI 状态迁移 + 存储 | 新建/重命名/删除标签与分组、移分组、目标分组保留、折叠状态 |
| `TagGroupNodeViewModel.cs` | `frameshelf-ui::components`（分区标题/行组件数据）+ `core::rules::tag_group` 输出 | UI 派生 | 分区标题/折叠/可管理标志 |
| `TagRowViewModel.cs` | `frameshelf-ui::components`（标签行派生）+ 状态方法 | UI 派生 | 标签行与 `MoveTargets` 由规则生成，不持久 |
| `TagGroupOptionViewModel.cs` | `core::rules::tag_group`（`TagGroupOption`）+ UI | 纯规则输出 | “未分组”作为 `None` |
| `TagMoveTargetViewModel.cs` | `core::rules::tag_group`（移动目标） | 纯规则输出 | 排除当前分组/未分组 |
| `TagGroupRules.cs` | `frameshelf-core::rules::tag_group` | 纯规则（直接下沉） | `Build/BuildOptions/BuildMoveTargets/排序/折叠键/UngroupedKey` |
| `TagPickerDialogViewModel.cs` | `frameshelf-ui::app_state::dialogs`（`TagPickerDialogState`）+ `dialogs::tag_picker` | UI 状态迁移 | 搜索/分组过滤/隐藏已添加/显示已添加切换/确认结果 |
| `TagPickerItemViewModel.cs` | `frameshelf-ui::app_state::dialogs`（条目状态）+ 组件 | UI 派生 | assigned/partial/checked 状态 |
| `TagPickerGroupViewModel.cs` | `frameshelf-ui::app_state::dialogs` + 组件 | UI 派生 | 搜索时强制展开的分区 |
| `DuplicateVideosDialogViewModel.cs` | `frameshelf-ui::app_state::duplicate` + `views::duplicates_window` / `dialogs`；扫描在 `core::services::duplicate_scan` | UI 状态机 + 核心服务 | 扫描阶段/取消/generation、容差重分组、手动合并/保留/取消合并、勾选移出、第二播放器、结果 |
| `DuplicateGroupViewModel.cs` | `frameshelf-ui::app_state::duplicate`（`DuplicateGroupState`）+ 组件；标题/详情文案纯函数 | UI 派生 | `is_expanded` 默认展开；`IsAlone/IsManual` 来自 `VisualKind` |
| `DuplicateItemViewModel.cs` | `frameshelf-ui::app_state::duplicate`（`DuplicateItemState`）+ 组件；相似度/默认勾选可下沉 `core::rules::duplicate_scan` | UI 派生 + 规则 | `is_checked/is_current/is_selected`；缩略图走共享缓存 |
| `DuplicateScanRules.cs` | `frameshelf-core::rules::duplicate_scan` | 纯规则（直接下沉） | 容差选项/吸附、锚点聚类、按画面拆分、建议保留、手动重分组 |
| `ImportDialogViewModel.cs` | `frameshelf-ui::app_state::dialogs`（`ImportDialogState`）+ `dialogs::import`；导入在 `core::services::import` | UI 状态迁移 + 核心服务 | 来源、模式不变量、候选枚举取消、实际执行模式文案、进度/结果/错误 |
| `MoveToDialogViewModel.cs` | `frameshelf-ui::app_state::dialogs`（`MoveToDialogState`）+ `dialogs::move_to`；`SourceFolder` 规则可下沉 `core::rules::folder_tree` | UI 状态迁移 + 规则 | 独立目标树（自然排序、根展开、预选初始文件夹） |
| `NewLibraryDialogViewModel.cs` | `frameshelf-ui::app_state::dialogs`（`NewLibraryDialogState`）+ `dialogs::new_library` | UI 状态迁移 | 文件夹/名称联动建议、校验 |
| `MediaItemViewModel.cs` | `frameshelf-core::models::MediaRecord/MediaMetadata` + `frameshelf-ui::app_state::browse::MediaItem`；缩略图在 `thumbnails` | 模型 + UI 状态 | `IsSelected/IsMissing` 运行态；标签/评分更新 |
| `MediaRowViewModel.cs` | 删除（视图用 `virtual_rows`/`virtual_grid` 按 `items_per_row` 派生） | UI 布局派生 | 不再保存行集合 |
| `MediaMarkerViewModel.cs` | `frameshelf-core::models::MediaMarker` + `frameshelf-ui::app_state::preview::MarkerState` + 组件 | 模型 + UI | 时间文本/比例/备注/Tooltip 派生 |
| `StarViewModel.cs` | `frameshelf-ui::components::star_rating`（由 `primary.rating` 派生） | UI 组件 | 无状态集合 |
| `TagAssignmentViewModel.cs` | `frameshelf-ui::app_state::detail`（`TagAssignment` 派生）+ `components::tag_chip` | UI 派生 | 部分状态文案“（部分）” |
| `TagFilterItemViewModel.cs` | `frameshelf-ui::app_state::browse`（派生自 `catalog.tags` + checked ids）+ 视图 | UI 派生 | 显示文本“名称（N）” |
| `MetadataIndexRules.cs` | `frameshelf-core::rules::metadata_index` | 纯规则（直接下沉） | `ResolveScope`：仅时长排序 + 真实文件夹才有 scope，汇总节点/其他排序无 |
| `RevealRules.cs` | `frameshelf-core::rules::reveal` | 纯规则（直接下沉） | `Target`：库内用相对路径 folder，外部引用用绝对目录；`FolderLabel`；`CanReveal`（根目录无节点） |
| `BrowseDropRules.cs` | `frameshelf-core::rules::browse_drop` | 纯规则（直接下沉，文件存在性通过 fs 检查，不依赖 Windows API） | 路径过滤/去重/MediaFormats |
| `BrowseOptions.cs`（SortOption/RatingFilterOption/TagMatchOption） | `frameshelf-core::models`（`MediaSortField/TagMatchMode` 等枚举）+ `frameshelf-ui` 选项标签表 | 模型 + UI 常量 | 显示标签保持中文原文 |
| `PlaybackRateOption.cs` | `frameshelf-core::models::PlaybackRates` + `frameshelf-ui::app_state::preview` 选项 | 模型 + UI | 0.5–2× 档位吸附与格式化 |

### 7.2 Services（21 个实现/工具文件；11 个接口文件随对应实现合并列出）

| legacy 文件 | 新 crate / 模块 | 类型 | 说明 |
| --- | --- | --- | --- |
| `AppSettingsService.cs`（+`IAppSettingsService.cs`） | `frameshelf-core::services::settings`（+ `models::AppSettings`；路径由调用方传入） | 纯逻辑（可直接下沉） | 20 字段读写/清洗、旧像素字段换算、原子写、损坏改 `.bad`、recentLibraries/dialogSizes 边界规则 |
| `BackgroundWork.cs` | `frameshelf-core::store` 的串行 worker / `frameshelf-core::services` 通用串行执行器 | 纯并发工具 | 单队列串行执行磁盘/DB 操作；不在 UI 线程执行 |
| `DialogService.cs`（+`IDialogService.cs`） | 弹窗/消息框状态与方法在 `frameshelf-ui::app_state::dialogs` + `dialogs/*`；文件/文件夹选择用 Rune `Tx::open_file/open_files/open_folder/open_folders`（`native-file-dialog` feature） | UI + 平台（原生对话框） | 不再由服务层直接创建窗口；`NewLibraryRequest/MoveToRequest/DuplicateDialogResult` 变为状态结果 |
| `DuplicateScanService.cs`（+`IDuplicateScanService.cs`） | `frameshelf-core::services::duplicate_scan` | 核心服务（编排；依赖元数据/缩略图 trait） | 四步流程：补齐时长（批 24、暂停 10ms、与索引共用读取器）→ 查询过滤缺失/不可读 → 缩略图 dHash（画面比对可关，只对可能匹配的候选）→ 分组（结果含候选供 UI 重分组）；进度回调由 UI 节流/按 generation 过滤 |
| `FfmpegThumbnailGenerator.cs`（+`IThumbnailGenerator.cs`） | `frameshelf-media::ffmpeg` | 媒体/平台子进程 | 命令行保持一致，超时/取消杀进程；PATH 或 `settings.ffmpegPath` 查找；Windows 实现，其他平台后续替换 |
| `FolderScanner.cs`（+`IFolderScanner.cs`） | `frameshelf-core::services::folder_scanner` 或 `import` 内模块 | 纯逻辑（std fs） | 按媒体扩展名枚举、跳过 `.frameshelf`、权限错误吞掉、按文件名 CurrentCultureIgnoreCase 排序 |
| `ImportService.cs`（+`IImportService.cs`） | `frameshelf-core::services::import` | 核心服务（文件系统，无平台 API） | 候选枚举、复制/剪切/引用、冲突自动重命名、重复跳过、事务批量入库、取消保留已导入、空目录清理 |
| `LibraryOrganizer.cs`（+`ILibraryOrganizer.cs`） | `frameshelf-core::services::organizer`；回收站调用 `core` trait → `frameshelf-platform-win::recycle_bin` | 核心服务 + 平台（回收站） | 文件夹列举/新建/重命名/删除、移动、单个/批量重命名（`BatchRenameRules`）、移出；失败时文件/记录回滚语义 |
| `LibraryService.cs`（+`ILibraryService.cs`） | `frameshelf-core::services::library` | 核心服务（fs + 存储） | 创建/打开/校验 `library.json` 与 schema 版本、目录布局与隐藏属性（隐藏属性尽力而为→平台提示/可选 trait） |
| `MediaInfoMetadataService.cs`（+`IMetadataService.cs`） | `frameshelf-media::mediainfo`；trait 定义在 `core::traits` | 媒体（平台 DLL 加载） | `libloading` + `LOAD_WITH_ALTERED_SEARCH_PATH`、UTF-16 路径、`FileSize`/Duration ms/帧率优先 Num/Den、码率 `round_ties_even`、每次新建/销毁句柄；图片宽高由 Skia 兜底 |
| `MediaPlaybackCoordinator.cs` | `frameshelf-core::services::playback_coordinator` | 纯逻辑（同步原语） | 路径引用计数、RAII lease、异步等待与取消通知；无 Rune/平台依赖 |
| `MetadataIndexer.cs` | `frameshelf-core::services::metadata_indexer` | 核心服务（后台编排） | 仅按 scope 遍历未元数据视频、批 24、id 游标、暂停 10ms、进度/结束回调带 Indexed；scope 切换/停止语义由 UI 状态配合 |
| `ThumbnailService.cs`（+`IThumbnailService.cs`） | `frameshelf-core::services::thumbnail_service` | 核心服务（编排；调用生成器 trait、缓存、播放协调） | 缓存检查（mtime 新鲜度/缺失）、单飞去重、播放占用延后+取得串行锁后复查、Shell→ffmpeg/Skia 回退、临时文件原子改名、触达与上限检查 |
| `ThumbnailCache.cs` | `frameshelf-core::services::thumbnail_cache` | 纯逻辑（fs） | 顶层 `.jpg` 枚举、容量累计、按 LastAccessUtc 升序删到 90%、access time touch 节流、上限 0/负数语义 |
| `ThumbnailFingerprint.cs` | 算法 `frameshelf-core::rules::thumbnail_fingerprint`（9×8 灰度/汉明距离/阈值）；解码由 `frameshelf-media::image` 提供 | 纯规则 + 媒体解码 | dHash 与旧版 39 行输出逐字节一致；距离 ≤10（84%）相似；不应用 EXIF 方向 |
| `ShellThumbnailGenerator.cs` | `frameshelf-platform-win::shell_thumbnails`（`IShellItemImageFactory` 常驻 STA 队列） | 平台（Windows COM） | `SIIGBF_THUMBNAILONLY` 优先/图标排除两遍策略、30s 超时、HBITMAP→GetDIBits(top-down 32bpp BGRA)→RGBA 直通 alpha（全 0 才强制不透明）、失败 vs 无缩略图分类 |
| `SkiaImageThumbnailGenerator.cs` | `frameshelf-media::image`（缩略图部分） | 媒体（skia-safe） | 480 框内缩放、白底不透明、JPEG q85；`image-preview` spike 修正了解码采样并统一 RGBA 输出 |
| `SqliteLibraryStore.cs`（+`ILibraryStore.cs`） | `frameshelf-core::store`（+`core::models`） | 存储（rusqlite 单 worker） | 8 表 schema/迁移/幂等补列补表、`library_info`、所有参数化查询/事务、WAL/外键、不提升 schema_version；模型可序列化 |
| `VideoDurationReader.cs` | `frameshelf-core::services::video_duration_reader`（或 `metadata` 内模块） | 核心服务 | 统一“播放占用等待→文件存在检查→MediaInfo→空行/缺失不写行”语义，索引器与查重共用 |
| `NullMetadataService.cs` / `NullThumbnailService.cs` | 测试替身（`frameshelf-core` 测试/`frameshelf-ui` headless 测试） | 测试工具 | 不进入生产接线 |

### 7.3 Models 与 Helpers（补充映射；文件级）

| legacy 文件 | 新 crate / 模块 | 类型 | 说明 |
| --- | --- | --- | --- |
| `Models/AppSettings.cs` | `frameshelf-core::models::settings`（`AppSettings`, `RecentLibrary`, `WindowSize`） | 模型（serde JSON camelCase 契约） | 字段名/默认值与 `settings.json` 完全一致；旧字段 `leftColumnWidth/rightColumnWidth` 只在读取时换算 |
| `Models/Library.cs`、`LibraryManifest.cs` | `frameshelf-core::models::library` | 模型 + 路径规则 | 目录常量、`library.json` 3 字段、`try_get_relative_path`、`.frameshelf` 排除；隐藏属性/路径规范化保持兼容 |
| `Models/MediaRecord.cs`、`MediaItem.cs`、`MediaKind.cs`、`MediaLocationKind.cs` | `frameshelf-core::models::media` | 模型（serde） | 记录字段与路径解析；`MediaSource` 抽象（§8） |
| `Models/MediaMetadata.cs`、`MediaMarker.cs` | `frameshelf-core::models::metadata` / `marker` | 模型 | 元数据字段、标记备注规范化 `NormalizeNote`（trim、≤200） |
| `Models/MediaQuery.cs`、`FolderEntry.cs`、`FolderOrderState.cs` | `frameshelf-core::models::query` / `folder` | 模型（serde） | 筛选/排序/随机种子、文件夹计数、排序模式与手动顺序 |
| `Models/DuplicateScanModels.cs` | `frameshelf-core::models::duplicate` | 模型（serde） | 容差/选项/候选/分组/结果/阶段与进度 |
| `Models/ImportModels.cs`、`MoveResult.cs`、`MediaRemovalResult.cs`、`MediaOperationProgress.cs`、`BatchRenameResult.cs` | `frameshelf-core::models::operations` | 模型（serde） | 导入请求/进度/结果；整理操作结果与逐文件进度 |
| `Models/BatchRenameRules.cs`、`RatingNoteRules.cs`、`PlaybackRates.cs`、`MediaFormats.cs`、`BrowseZoom.cs`、`ColumnRatios.cs`、`Tag.cs`、`TagGroup.cs` | `frameshelf-core::rules` / `models` | 纯规则/模型（直接下沉） | 批量命名 Windows 规则、备注规范化、倍速吸附、格式白名单（含动画扩展名）、缩放夹取、列比例归一化、标签模型；全部无平台依赖 |
| `Helpers/AnimatedImage.cs`、`AnimatedImageLoader.cs`、`SkiaImageLoader.cs` | `frameshelf-media::image` | 媒体（skia-safe） | 动图 disposal 状态机/限额/时长归一化、静态图采样缩放与 EXIF 摆正；纯计时逻辑（帧索引/时长）可保留在 core 或 media 并单测 |
| `Helpers/ThumbnailLoader.cs` | `frameshelf-ui::app_state::thumbnails`（Pixels LRU 300、token/pending）+ 视图可见行请求；解码在后台 | UI 状态 + 媒体解码 | 旧 4 路并发与 LRU 300/失败记忆/清空语义迁移；适配 `Pixels` 新句柄策略 |
| `Helpers/DialogSizeMemory.cs` | `frameshelf-core::rules::window_size`（`WindowSizeRules::TryClamp`）+ `frameshelf-ui` 弹窗壳保存/恢复；键常量在 UI/core | 纯规则 + UI | 4 个不可改名键 `duplicateVideos/importMedia/moveTo/tagPicker`；关闭时夹取保存、打开前夹取居中 |
| `Helpers/WindowSizeRules.cs` | `frameshelf-core::rules::window_size` | 纯规则（直接下沉） | 非法值返回 false、兜底最小 200×150、工作区小于最小值时最小值优先 |
| `Helpers/NaturalStringComparer.cs` | `frameshelf-core::traits::NaturalSort` + `frameshelf-platform-win::natural_sort`（`StrCmpLogicalW`） | 平台 trait | 非 Windows 平台后续用其他实现；core 规则接受比较器注入 |
| `Helpers/WindowActivation.cs` | `frameshelf-platform-win::window`（Win32 兜底）+ `frameshelf-ui` 流程（Rune `WindowHandle` 优先） | 平台 + UI | 置顶切换+激活、AttachThreadInput 兜底、最小化还原 |
| `Helpers/TreeScroll.cs` | `frameshelf-ui::views::folder_tree` 的滚动策略（只滚到可见/居中，已完全可见不动） | UI 行为 | 实现依赖 Rune 滚动/元素矩形查询，具体 API 在 Phase 3 选定 |
| `Helpers/DispatcherProgress.cs` | 后台进度通道 + 50–100 ms 节流合并（`progress` 状态） | 并发/UI 模式 | 用 epoch 丢弃迟到报告，替代“同步等待 UI 处理”的旧做法 |
| `Helpers/FormatHelpers.cs` | `frameshelf-core` 或 `frameshelf-ui` 的纯格式化函数（大小/时长/时间/码率/帧率/分辨率） | 纯函数 | 无平台依赖；文本与旧版一致 |
| `Views/MainWindow.xaml.cs`（窗口布局/几何） | `frameshelf-ui::views::main_window`/`theme` + `layout` 状态 + `frameshelf-app` 窗口注册/placement | UI + 平台（窗口） | 比例布局/分隔条/最小尺寸/窗口几何恢复与保存；`Window_PreviewKeyDown` 路由迁到 `shortcuts.rs` |

**纯规则、可直接下沉（无平台依赖）清单**：`BatchRenameRules`、`FolderTreeRules`、`DuplicateScanRules`、`TagGroupRules`、`RevealRules`、`WindowSizeRules`、`MetadataIndexRules`、`BrowseDropRules`、`MediaFormats`、`RatingNoteRules`、`PlaybackRates`、`BrowseZoom`、`ColumnRatios`、`ThumbnailFingerprint` 算法、`AppSettings` 清洗/旧字段换算、`FormatHelpers`、`MediaQuery`/模型。
**依赖平台（放 media/platform crate 或通过 trait 注入）**：Shell 缩略图（COM STA）、回收站（IFileOperation/SHFileOperationW）、自然排序（StrCmpLogicalW）、默认程序打开/资源管理器定位（ShellExecuteEx/壳 API；Rune `Tx::open_path/reveal_path` 可用时优先）、窗口置顶激活兜底、libmpv（动态库/子 HWND/GPU 输出）、MediaInfo 原生 DLL 加载、ffmpeg 子进程（PATH/Windows 进程）、skia-safe 预编译二进制（跨平台但各平台构建不同）。

---

## 8. 跨平台预留（计划 §2.5）

本期只交付 Windows，但从现在遵守以下约束：

1. **Crate 边界**：`frameshelf-core` 不依赖 Windows crate、Rune 或任何 UI 类型；平台能力通过 `core::traits` 注入（`ShellThumbnails`、`RecycleBin`、`NaturalSort`、`ShellOpen`、`WindowControl`、`MediaPlayerFactory` 等）；Windows 实现全部在 `frameshelf-platform-win`（后续 `frameshelf-platform-android`）。`frameshelf-media` 的 mpv/mediainfo/ffmpeg 实现可用 `#[cfg(target_os = ...)]` 隔离，核心接口/数据模型不依赖它们。
2. **`LibraryBackend` 抽象**：
   - `LibraryBackend` 是 `frameshelf-ui` 访问当前资源库的唯一入口：查询媒体/计数/文件夹/标签/分组/元数据/标记/评分/标签写操作/文件夹顺序/视频时长查询等（见 `ILibraryStore` 方法面）；本地实现 `LocalLibraryBackend` 包装 `SqliteLibraryStore` + 本地服务；后续远端实现通过 `RemoteLibraryBackend` 提供同一组方法（分页查询条件/结果、媒体详情、缩略图标识、进度标记、标签/评分更新等模型全部 `serde` 可序列化）。
   - 可写操作（导入/整理/移出/重命名/回收站）在 trait 上明确“仅本地支持/返回不支持的语义”，避免 UI 假设本地路径；UI 调用的 `lookup_media_path` / `resolve_url` 由 backend 给出。
3. **`MediaSource`**：媒体来源抽象为 `MediaSource::{Local(PathBuf), Remote(Url)}`（或在 `MediaRecord` 之外由 backend 解析得到）；播放器 trait 接受 `MediaSource`（libmpv 可直接播 `http(s)` URL，为 Phase 6 局域网流预留）；缩略图/原图请求通过 `ThumbnailId`/`MediaId` 与 backend 获取，不在 UI 直接 `File::open` 资源路径（本地实现内部解析）。现有 SQLite 路径格式保持冻结（Windows 反斜杠相对/绝对路径字符串），协议层负责与 `MediaSource` 互转。
4. **模型可序列化**：`MediaRecord`、`Library`/`LibraryManifest`、`MediaMetadata`、`MediaMarker`、`MediaQuery`（含排序/筛选/随机种子）、`DuplicateScanModels`、`Tag`/`TagGroup`、`ImportModels`、`AppSettings` 等核心结构派生 `serde::{Serialize, Deserialize}`；字段命名沿用现有 JSON 契约（`library.json`/`settings.json` 严格 camelCase 兼容，其他模型用内部协议命名但保持稳定）；UI 运行态（选择、滚动、展开、对话框、Pixels、NativeView、TextEdit）不需要序列化，与模型分离。
5. **UI 响应式布局意识**：
   - 三栏/上下分区按比例布局与最小尺寸约束，不使用固定窗口绝对坐标；`views` 从 `Cx::window_size`/布局探针获知可用尺寸并重新分配（类似 `column_layout` water-filling 最小宽度）；为窄屏/触控（Android）预留断点/单栏切换的可能，组件不假设桌面窗口大小。
   - 快捷键/鼠标交互集中到 `shortcuts.rs` 与区域焦点上下文，组件提供语义 role/label/key，便于后续触控/无障碍映射；不把 Windows 专属行为（右键菜单、文件对话框）硬编码进业务组件，通过 `Tx::popup_menu`/platform trait 调用。
   - 状态层的操作（选择、筛选、标签、查重手动分组、进度）不依赖窗口数量或桌面模态概念；弹窗/第二窗口视为可替换的呈现层，核心流程（例如查重返回移除/定位）由状态方法完成。
6. **不写网络代码**：Phase 6 前不引入 HTTP 服务端、mDNS、同步协议或 Android 构建；只落实 trait、serde 模型与响应式布局习惯，避免后续推倒重来。

---

## 9. 待确认问题（需 Phase 1 决策/验证）

1. **Rune `native-file-dialog` feature**：drag-drop spike §6.1 实测默认 features 不含该 feature，`Tx::open_file/open_folder` 会回调错误；根 `Cargo.toml` 的 `rune` 依赖现已启用 `native-file-dialog`（`cargo check` 与 `rune check --pins-only` 通过）。Phase 1 接入文件/文件夹选择时确认回调语义与 spike 一致即可；若后续升级 Rune revision，需要复核该 feature 是否仍存在。
2. **`AppHandle` 获取方式与后台回写通道**：`RUNE_API_NOTES` 核实了 `AppHandle::update/update_if` 签名，但未写清在 `AppSpec` 主窗口入口如何取得 `AppHandle`（`setup` 只给 `Waker`）；Phase 1 需在固定 revision 验证：主窗口后台结果用 `AppHandle` 回写，还是统一用 `Waker` + 通道在 `AppSpec::poll` 排空（spike 已验证后者可用）；并验证 `Latest<T>` 与 `Waker` 的 headless 行为。选定后封装统一 `spawn_result(...)` 帮助函数，避免各模块各写一套。
3. **`AppState` 与 Rune 类型的耦合/可测性边界**：`NativeView`、`Pixels`、`TextEdit`、`Live` 放在 `AppState` 是否影响 headless/纯单元测试构造；是否把“纯数据子状态”（`library`/`browse`/`dialogs` 数据 + 状态方法）拆成不依赖 Rune 的模块、由 `AppState` 持有；建议 Phase 1 先定 `app_state` 子模块文件边界与测试构造方式。
4. **查重窗口第二 OS 窗口 + 第二个 `native_view` 的实机行为**：mpv spike 只在同一 Rune 窗口内两个槽模拟双播放器，未验证真实第二 OS 窗口（`App::shared_window` + `native_view` + 独立 `mpv_handle`）；drag-drop spike 也未验证独立第二窗口的模态/置顶关系。Phase 4 实机确认共享 `AppState`、窗口关闭销毁顺序、点击视频焦点与快捷键；若 Rune 第二窗口 `native_view` 异常，评估在第二窗口用独立 `PreviewState` 或退路（见计划风险表）。
5. **`NativeView` 槽生命周期与 `wid` 创建时机**：槽是否随 `PreviewState` 常驻创建（`NativeView::new()` 在构造时）还是首次播放时创建；应用子 HWND 在 `window_handle()` 可用（`in_window`）后何时创建；`show_video=false` 时视图不渲染 `.native_view` 是否导致容器 parked 后再次挂载仍可复用同一 `wid`（Rune 文档称 unmount 只隐藏、槽保留，未在 libmpv 组合下验证）；mpv 句柄在 stop/切换后保留重用 vs 销毁重建的取舍（计划已定“关闭查重窗口销毁第二个句柄”，主预览句柄保留需实测稳定性与文件释放）。
6. **播放器释放与文件操作的同步**：mpv `stop` 是命令异步执行，UI 在重命名/移动/移出/删除文件夹/查重结果移出前如何确认文件句柄已释放（等待 `core-idle`/`path` 为空属性事件并设超时？还是由后台任务执行前再检查独占打开失败重试？）；若超时或释放失败如何提示。以及 `DetailViewModel` 元数据提取绕过 `MediaPlaybackCoordinator` 的旧差异是否统一由新协调器覆盖（计划要求元数据/缩略图延后）。
7. **标记点击行为差异**：旧 `PreviewViewModel.JumpToMarker` 在 `_player` 或 `_media` 为空（从未播放或停止后）只提示“视频尚未准备好，无法跳转”，而 `docs/ARCHITECTURE.md` §4.5 描述“点击圆点或标记块跳转到对应进度并开始播放”；新实现是否允许从封面态点击标记直接启动播放并跳转（推荐，与文档一致），还是保持旧源码行为？两种都会影响 `pending_seek_ms` 与占用获取时机。
8. **缩略图显示缓存与 `Pixels` 策略**：主窗口与查重窗口是否共用同一份 LRU 300（旧版各自 `ThumbnailLoader` 实例）；LRU 逐出如何处理当前可见/已挂载卡片持有的 `Pixels`；`Pixels::from_rgba`/`from_shared`/`from_rgba_gpu_only`/`ImageCache::rgba_into` 哪个在内存与更新频率上最优；Rune `Pixels` 期望直通还是预乘 alpha（`image-preview` spike §8 与 shell spike 均输出直通 alpha，但未在 Rune 中实测）；缩略图到达的批量提交间隔与卡片/行 `memo` 失效粒度，需在 Phase 1/3 用 10k 夹具验证不出现每帧整树重建。
9. **WebP / APNG / AVIF 解码路径**：`image-preview` spike 实测 `skia-safe 0.159` 默认预编译包不含 WebP 解码器；`animated-formats` spike（`docs/spikes/animated-formats.md`）已给出可行方案：WebP + APNG 用 `image 0.25.10`（`webp` + `png` feature，纯 Rust，`MIT OR Apache-2.0`），AVIF 用 `av1oxide 0.6.2`（`BSD-2-Clause`，二进制约 +10.6 MiB，YUV 与 ffmpeg 逐采样一致）或 ffmpeg 子进程兜底（注意选动画轨）。不采用 `webp 0.3.1` / `libwebp-sys 0.9.6`（vendored libwebp 1.3.1 早于 CVE-2023-4863 修复），不采用 `rune-image` 高层 API 处理动图（预乘误差、无帧元数据、mip 预算超限会退回单帧）。Phase 1 需最终选定 AVIF 方案并补测试，确保与 GIF 同样的动图语义和限额。
10. **动图/大图的内存与解码参数**：旧版解码 `maxPixels` 传的是预览面板尺寸，但静态图解码上限实际为 `clamp(longest_side*4, 512, 4096)`、动图上限 `min(panel, 2048)`；Rune 逻辑点、物理像素与 GPU 纹理内存关系下应传什么上限？旧版 300 帧/256 MB 预算不含 `Pixels`/纹理副本，是否把上传副本计入预算或降低目标尺寸；每帧 `Pixels` 预生成还是按需用 `from_shared` 构造/缓存；WebP 等格式接入后限额是否统一。
11. **`dialogSizes` 与 Rune 窗口几何**：`WindowSizeRules` 与旧设置保存的是 WPF 外框 DIP；Rune 的 `WindowPlacement`/`on_placement` 以什么几何（外框/客户区、逻辑/物理、最大化 restore bounds）报告和设置；`Tx::open_shared_window(SharedWindowSpec)` 打开时传入的尺寸是内容区还是外框，如何与旧 `dialogSizes` 兼容并在多显示器/缩放变化下夹取到工作区；真实显示器工作区 API 在固定 revision 的使用方式（spike 2.3 仅用常量模拟）。
12. **弹窗实现与嵌套策略**：采用 rune-kit `Dialog` 还是自绘 `dialog_shell`（`rune-kit` API 未在 `RUNE_API_NOTES` 核实）；`El::modal_tx/.on_escape/.focus_return/.default_button` 已验证但 `El::modal` 自动隐藏 native_view 宿主、圆角裁剪、滚动裁剪等尚未实机验证（mpv spike §8）；旧版 `MessageBox` 可能叠加在导入弹窗之上，需确定模态层是单槽枚举还是叠加栈、焦点归还顺序；无边框拖拽/系统标题栏与关闭按钮行为。
13. **主窗口布局/滚动细节 API**：旧版分隔条 5 px 视觉/命中区与 Rune 建议的 8 px 命中区取舍（比例换算公式仍按旧契约 5 px×2）；普通滚轮“一格固定一行”在 Rune 的 `on_wheel`/`ScrollSpec` 下如何实现（是否用 `on_wheel` 自行换算偏移 + `scroll_to_*`，注意 `scroll_to_instant` 每帧调用会触发 debug 性能提示）；文件夹树“定位滚动”只用 Rune 原生滚动还是自建树组件（`rune-kit` Tree/FileTree 未核实）；`on_scroll_offset` 探针在虚拟化列表重建后的取整误差。
14. **搜索防抖与提交语义**：旧版搜索框每次文字变化 300 ms 后查询（`SearchDebounceMilliseconds`），但 rune-ui spike 的搜索是 Enter 提交；新实现是否保留“输入即防抖查询 + Enter 立即提交 + Esc 失焦（第一次）”，查询走 `Latest<T>` 还是 `wake_after_key`；中文 IME 组合态下 `on_input_change` 只在 Commit 触发，不额外查询中间拼音；重命名输入框 Esc 需用 `.on_key_preview` 捕获（保留 Rune IME 组合态守卫）并确认不破坏“第一次 Esc 失焦”的通用行为。
15. **设置写入时机与失败策略**：旧版多处同步 `Save()`（缩放/倍速/容差/评分备注/弹窗关闭/主窗口关闭/添加最近库），写入失败静默；新实现是否改为后台串行合并写快照（UI 立即生效、写失败下次再试/仅日志），还是保留同步原子写；`AppState.settings` 与磁盘不一致时的恢复策略。
16. **文件夹树/列表的派生状态存储方式**：树节点、标签分区、查重分组是由 core 规则每次从模型+展开/选中集合派生（视图用 `memo`/`region_with` 减少重算），还是在 `AppState` 缓存构建结果并手工维护？建议 Phase 1 先定义数据模型与纯函数，Phase 3 根据 `memo` 行为决定是否缓存；同步确认文件夹节点 key 的路径编码规则与 headless 测试断言。
17. **查重扫描共享目录与进度**：查重窗口扫描（采集时长/计算指纹）与主窗口时长索引可能同时访问同一资源库和缩略图服务；是否对同一文件/缩略图生成通过 SQLite worker 与缩略图单飞合并自然串行（旧版 `DuplicateScanService` 与 `ThumbnailService` 共享 `MediaPlaybackCoordinator` 与存储），还是需要在应用层禁止同时运行；`is_busy` 是否也覆盖查重扫描（旧版 `CanFindDuplicates` 只看 `!IsBusy`，但打开查重后主窗口被模态挡住）。
18. **列表/详情刷新与播放状态交互**：播放中浏览区刷新（标签/评分变更）重建记录对象时不重启预览已由 `IsSameMedia` 保证（存 `id+stored_path`），但删除/移动/重命名后若当前预览媒体身份变化应如何停止/恢复封面、重命名后新路径如何更新 `current_path`；`RevealInBrowserAsync` 跳转绕开文件夹树回调时需显式重算时长索引范围（旧版历史修复），新状态方法需保持该不变量。
19. **旧版 `docs/ARCHITECTURE.md` 与源码不一致点**：`PreviewViewModel` 标记点击（见第 7 条）、`docs/ARCHITECTURE.md:165` “文件修改后重新提取元数据”在归档源码中无调用点（`DATA_COMPATIBILITY.md` §8 第 6 条）、`library_info` 键描述差异（同一文档 §8 第 1 条）；Phase 1 需决定是按源码行为对齐还是按文档补齐，并记录到验收清单。
20. **启动/命令行参数**：`--library` 之外 Rune debug 工具自带 `--snap/--tree/--script/--size/--video` 等参数，mpv spike 曾因自定义 `--video` 被 Rune 吞掉；CLI 自定义参数需避开这些名字并明确 headless 测试与发布构建的差异；启动失败/最近库失效/无参数时的状态提示沿用 `InitializeAsync` 语义。

---

## 10. 主要输入依据

- `docs/RUST_REWRITE_PLAN.md` §2.2–2.5、§3 Phase 0–4、§5 风险表、§6 测试策略
- `docs/RUNE_API_NOTES.md`（固定 revision 已核实 API、`Pixels::replace` 不存在、`El::virtual_rows/virtual_grid/virtual_grid_cols`、`NativeView`、`El::on_drop_files`、`Tx::wake_after_key`、`Latest<T>`、`AppHandle::update*`、`headless` 能力）
- `docs/DATA_COMPATIBILITY.md`（settings 20 字段、schema、缩略图缓存文件契约、丢失文件运行态）
- `docs/spikes/rune-ui.md`、`mpv-native-view.md`、`drag-drop.md`、`image-preview.md`、`shell-thumbnail.md`、`mediainfo-ffi.md`、`recycle-bin.md`
- `legacy/wpf/src/FrameShelf.App/ViewModels/*.cs`、`Services/*.cs`、`Models/*.cs`、`Helpers/*.cs`、`Views/MainWindow.xaml(.cs)`、`Views/*Dialog.xaml`
- `docs/ARCHITECTURE.md`（交互规格与历史修复点）
