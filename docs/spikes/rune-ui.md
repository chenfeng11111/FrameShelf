# Phase 0 Spike 1：Rune 基础 UI 能力验证（假浏览界面）

> 记录日期：2026-12-19
> Rune 固定 revision：`60cc4d6173295bc40ed772d48fe60587ee4b1669`（本地核对 checkout：`C:\Users\chenf\AppData\Local\Temp\opencode\rune`，下文 Rune 源码路径均相对于该目录）
> Spike 代码：`spikes/rune-ui/`（独立 Cargo workspace，不加入根 workspace；`edition = "2024"`，`rune` 依赖使用规范 GitHub 地址 + 固定 rev，无 `[patch.crates-io]`）
> 证据：`spikes/rune-ui/tests/spike.rs`（12 个 headless 集成测试）+ `src/ratios.rs` / `src/thumbs.rs` 内 9 个单元测试 + 实际 headless 截图（`--snap`）与 `--tree` 输出 + 性能测量程序 `rune-ui-perf`。测试与截图均在本机实际执行；**真实输入法候选框、原生弹出菜单等仅能人工确认的项目在文末单列，未声称已验证。**

## 0. 结论一览

| # | 能力 | 结论 | 核心 API（Rune 固定 revision） | 验证方式 |
| --- | --- | --- | --- | --- |
| 1 | 三栏 + 上下分区比例布局、分隔线拖拽、窗口缩放还原、最小宽度约束 | **可行** | `El::on_drag`（`Drag::dx` / `data_rect` / `phase` / `cancelled`）、`Cx::window_size`、`El::w/h/min_w/min_h`、`El::fill` | 纯函数单测 + headless 拖拽/缩放测试 + 截图 |
| 2 | 缩略图虚拟化网格（10,000 条、每行 2–10、Ctrl+滚轮缩放保持顶部条目、异步 `Pixels`、LRU 300、过期请求丢弃） | **可行（有若干坑）** | `El::virtual_rows` / `virtual_rows_version` / `virtual_overscan` / `on_visible_rows`、`El::equal_columns`、`El::on_wheel`、`El::on_scroll_offset`、`Pixels::from_rgba`、`El::pixels_fit`、`rune::task::spawn`、`AppSpec::poll`、`Tx::scroll_to_instant` | 纯函数/缓存单测 + headless 集成测试 + 性能程序 |
| 3 | 模态弹窗与第二个共享状态窗口；弹窗尺寸可记忆并夹取到工作区 | **可行（原生显示/多显示器需人工确认）** | `El::modal_tx` / `on_escape` / `autofocus` / `focus_return` / `default_button`、`Tx::open_shared_window(SharedWindowSpec)`、`Tx::close_window`、`Runtime::with_window` / `shared_window_keys` / `request_close_window` | headless 弹窗/共享窗口测试 + 截图；第二窗口 headless 实测 |
| 4 | 中文 `TextInput`：搜索框与重命名输入框、Enter/Esc、IME 组合态 | **可行（真实 IME 候选框定位需人工验证）** | `text_input` / `TextEdit`、`El::single_line` / `on_edit` / `on_submit` / `on_input_change` / `on_key_preview`、`Runtime::ime(Ime::Preedit/Commit)`、`Runtime::focused_preedit` / `ime_area` | headless 中文键入/IME 组合/Enter/Esc 测试 + 截图确认中文字形 + 源码核对 IME 守卫 |
| 5 | 右键菜单（卡片上下文菜单 + 下拉框选择器） | **可行（原生弹出显示需人工确认）** | `Tx::popup_menu`、`PopupMenu` / `PopupItem` / `PopupEntry`、`Runtime::popup_menu()` / `resolve_popup()`、`El::on_secondary_press` | headless 右键/resolve 测试（含禁用项、取消、picker） |
| 6 | 键盘路由：输入框/滑块/下拉框不丢方向键，浏览/预览区快捷键由应用处理，窗口级回退 | **可行** | `El::on_key`（`focusable(true)`）、`El::on_key_preview`、`El::on_step`、`Tx::focus` / `blur` / `focused` / `text_focused`、`AppSpec::on_key` | headless 逐键路由测试（记录各处理器收到的键） |
| 7 | 性能：10,000 条目滚动/缩放单帧耗时与内存量级，只挂载可见行 | **可行** | 同上虚拟化 + `Runtime::frame` / `stats.layout_nodes` / `elements()` | `rune-ui-perf` headless（release/debug）+ 外部采样进程内存 + 真实窗口空闲内存 |

## 1. 运行方式

```powershell
# github.com 不可直连时，只在当前 shell 进程注入镜像（不写 git 配置）
$env:GIT_CONFIG_COUNT="1"
$env:GIT_CONFIG_KEY_0="url.https://gh-proxy.com/https://github.com/.insteadOf"
$env:GIT_CONFIG_VALUE_0="https://github.com/"

cd D:\project\FrameShelf\spikes\rune-ui

# 21 个测试：9 个单元测试（比例换算/锚点/尺寸夹取/LRU/过期丢弃）+ 12 个 headless 集成测试
cargo test

# 交互窗口（真实桌面窗口）
cargo run --bin rune-ui-spike

# Headless GPU 截图 / 元素树（debug 构建自带 Rune tooling CLI；场景：default/thumbs/modal/modal-remembered/rename/search/scrolled）
cargo run --bin rune-ui-spike -- --scene thumbs --snap out.png --tree out.json --size 1280x800

# 性能测量（headless Runtime；--pause-ms 便于外部采样进程内存）
cargo run --release --bin rune-ui-perf -- --frames 360 --zoom 30
cargo run --release --bin rune-ui-perf -- --pause-ms 3000
```

`--snap` 已在本机用真实 GPU（`NVIDIA GeForce RTX 3060 Laptop GPU`，wgpu Dx12）成功生成 4 张 PNG（`thumbs` / `modal` / `search` / `rename`，含中文渲染）；`--tree` 生成包含 key/role/bounds/states 的 UI 树 JSON（可断言 `card-*`、`grid-row-5-*`、`split-*`、`tag-dialog` 等）。`--snap --size 1280x800` 在本机 200% 缩放下输出 2560×1600（逻辑视口 1280×800、scale 2.0）。截图文件位于临时目录 `C:\Users\chenf\AppData\Local\Temp\opencode\rune-ui-shots\`（未入库）。

## 2. 逐项验证详情

### 2.1 比例布局与分隔线拖拽 —— 可行

**实现**

- 比例规则完全复刻旧版 `ColumnRatios.Normalize`：默认左 `260/1296`、右 `380/1296`；`MinSide=0.02`、`MaxSide=0.85`、`MinMiddle=0.10`；非有限或 `<=0` 视为缺失回退默认；两侧和超过 `0.9` 时按比例缩小。上下分割沿用旧版 `ApplyRatio/GetRatio`：默认 `0.6`、范围 `0.15..=0.85`，非有限回退 `0.6`。
- 像素换算：`column_layout(window_width, left, right)` 用 `cx.window_size()` 得到窗口逻辑尺寸，扣除窗口左右 padding 与两条分隔条后按比例分配；再以 water-filling 方式保证左/中/右最小宽度（160/280/200 px）。窗口小于三栏最小宽度之和时以最小宽度之和布局（内容溢出并被裁剪），不会把任何一栏压没。
- 拖拽：4 条分隔条（`split-left` / `split-right` / `split-left-h` / `split-right-h`）各自 `.on_drag`：
  - `Phase::Down` 把起始 `(left_ratio, right_ratio)`（或上下比例）存进 `Drag::set_data_rect`；
  - `Phase::Move` 用 `d.dx`（**自按下以来的累计位移**，不是增量）除以 `pane_total`（或 `avail`）换算比例变化；左分隔条右拖 `left += dx/total`，右分隔条右拖 `right -= dx/total`（右栏在分隔条右侧）；调用 `drag_columns` / `drag_vertical` 归一化后立即写回 `AppState` 并写入 `persisted`（键名沿用旧版 `leftColumnRatio / rightColumnRatio / leftTopRatio / rightTopRatio`）；
  - `Phase::Up` 且 `d.cancelled()` 时恢复起始比例；否则再持久化一次。
- 拖拽回调通过视图每帧写入的 `LayoutProbe`（`Rc<Cell<f32>>` 内部可变性，不触发视图重跑）读取 `pane_total` / `avail`，不需要在处理器里猜布局尺寸。
- 比例是唯一持久状态：窗口缩放（`rt.set_viewport` 实测 1600×1000、900×600、640×480）后视图重新读取 `cx.window_size()` 按同一比例还原像素宽度。

**Rune API（源码依据）**

- `El::on_drag`：`crates/rune-el/src/el/handlers/press_drag.rs:223`；`Drag`（`phase/dx/dy/data_rect/cancelled/escaped`）：`crates/rune-el/src/el/handlers.rs:93-238`；`Phase`：`handlers.rs:82-87`
- `Cx::window_size`：`crates/rune-el/src/runtime/cx/window.rs:161`
- `Runtime::set_viewport`：`crates/rune-runtime/src/runtime/api/frame.rs:394`
- 布局构建器 `w/h/min_w/min_h/grow/px/pb`：`crates/rune-el/src/el/layout.rs:274-307`、`crates/rune-el/src/el/layout/spacing.rs:21-28,108`

**实测**

`layout_drag_writes_ratios_resize_restores_proportions_and_min_widths_hold` 通过：

- 1280×800 初始：`pane_total = 1248 = 1280 - 2×8 padding - 2×8 分隔条`；`左宽/总宽 = 0.2006`、`右宽/总宽 = 0.2932`（与默认比例误差 <0.002）；右栏预览/详情高度与 `vertical_layout(724, 0.6)` 误差 <0.75px。
- 左分隔条拖 `+100px`：`left_ratio` 增加 `100/1248`（误差 <0.004），`persisted["leftColumnRatio"]` 同步；左栏宽 +100px、中栏宽 -100px（误差 <2px）。右分隔条拖 `-80px`、右栏水平分隔条拖 `+40px`、左栏水平分隔条拖 `-30px` 同理。
- 拖过头 `+4000px`/`+5000px`：`left <= 0.85`、`left+right <= 0.90`、`right >= 0.02`，不跳回默认值。
- 设为 `(0.25, 0.30)` 后 `set_viewport(1600×1000)`：三栏宽度比例分别 0.25 / 0.45 / 0.30（误差 <0.002）；`900×600` 仍保持 0.25；`640×480` 下左/中/右宽度均不小于 160/280/200 px。

**已知坑与规避**

1. **旧版 `Normalize` 把非正数当“未保存”回退默认值**：如果直接对 `start + delta` 归一化，向左拖过头得到负数会突然跳回默认 0.26。拖拽换算必须先对拖拽侧 `.max(MIN_SIDE)` 再归一化（`ratios::drag_columns` 已处理并单测覆盖）。
2. `Drag::dx/dy` 是**累计位移**，不是每帧增量；用起始值 + `d.dx` 计算，切勿逐帧累加，否则会二次累积。
3. 上下比例的非有限值语义与左右不同（回退 `0.6`，有限值再 clamp 0.15..0.85），与旧版 `ApplyRatio`/`SanitizeRatio` 对齐。
4. 分隔条命中区宽 8px（`SPLITTER`），纯 `fill(t.bg)` 视觉上不显眼；可以加 hover_fill/绘制 2px 居中细线，不影响比例逻辑。

### 2.2 虚拟化缩略图网格 + 异步 `Pixels` + LRU + 过期丢弃 —— 可行（有坑）

**实现**

- 用 `El::virtual_rows` 承载 `ceil(10000 / cols)` 行，每行用 **`El::equal_columns(cols)`** 网格放 `cols` 张卡片（2–10 可调，默认 5，对应旧版 `BrowseZoom`）。行元素固定高度 `row_pitch(cols)`（`thumb_h + 24 标签 + 10 行距`，底部用 `.pb(10)` 留出行距），估算行高与实际测量完全一致，保证滚动偏移与缩放锚点可精确换算。
- 行 key：`grid-row-{cols}-{row}`，并设置 `.virtual_rows_version(cols)`，缩放换列时整表按新列数重建 key；卡片 key `card-{idx}`、缩略图 key `thumb-{idx}`。
- **只挂载可见行**：`.virtual_overscan(0.5, 0.25)` 把默认 2.0 视口的 overscan 收紧；`.on_visible_rows(|s, rows| { s.on_visible_rows(rows); false })` 只在可见行范围变化时回调：为 `rows.start*cols .. rows.end*cols` 的条目发缩略图请求，并丢弃已滚出范围的 `pending` 请求（返回 `false` 表示只是簿记，不额外触发视图重建；源码 `builders.rs:587-609`）。
- **异步缩略图**：`on_visible_rows` 内 `ThumbStore::request` 对未缓存且未在途的条目分配单调递增 `token`，调用 `rune::task::spawn("frameshelf-thumb-{item}", ...)` 在线程池里生成 64×48 RGBA 假缩略图并通过 `std::sync::mpsc::Sender` 回传；`AppSpec::poll`（`poll_thumbs`）每帧 `try_recv` 回收，只有 `pending[item] == Some(token)` 才 `Pixels::from_rgba(64, 48, rgba)` 写入缓存并返回 `true` 触发视图重建，否则 `stale_dropped += 1` 丢弃。
- **LRU 300**：`ThumbStore` 以 `step` 时钟维护最久未使用项；命中（可见范围刷新）时 `touch` 更新时间戳；插入超出 `cap=300` 时逐出最小 `step` 项；`thumbs.len()` 永远 `<= 300`。缓存只存 `Pixels` 句柄（`Pixels` 内部 `Arc`，`Clone` 廉价）。
- **缩放锚点保持**：`.on_scroll_offset`（闭包捕获 `Rc<ScrollProbe>` 的 `Cell`，不触发状态重建）记录当前 `offset_y`；`grid-scroll` 上的 `.on_wheel` 在 `ev.mods.ctrl || ev.mods.cmd` 时消费滚轮：滚轮向上（`dy<0`）放大 → 每行条目 -1，向下缩小 → +1，夹取 2..=10；用 `zoom_anchor(offset_y, old_cols, new_cols, old_pitch, new_pitch, items)` 求旧顶部条目 `top_item = floor(offset_y/old_pitch)*old_cols`，更新 `cols` 后立即 `tx.scroll_to_instant("grid-scroll", 0, (top_item/new_cols)*new_pitch)`，使顶部条目仍位于视口第一行（列位置随新列数变化）。普通滚轮返回 `false` 交给 Rune 滚动视口。
- **`Pixels` 写入**：该 revision **不存在 `Pixels::replace`**，使用 `Pixels::from_rgba(width, height, rgba)`（`crates/rune-image/src/pixels.rs:367`，`Vec<u8>` 零拷贝接管，不匹配尺寸时返回空句柄）；卡片用 `El::pixels_fit(pixels, SurfaceFit::Fill)`（`crates/rune-el/src/el/visuals/image.rs:27`）绘制，未加载时显示占位背景 + “加载中…”。

**Rune API（源码依据）**

- `El::virtual_rows`：`crates/rune-el/src/el/virtual_rows/builders.rs:103`（签名 `count, estimated_row_height, key: Fn(&S, usize) -> Cow<str>, build: Fn(&S, usize) -> El`）；`virtual_rows_version`：`builders.rs:224`；`virtual_overscan`：`builders.rs:300`；`on_visible_rows`：`builders.rs:601`
- `El::equal_columns`：`crates/rune-el/src/el/layout/place.rs:484`
- `El::on_wheel` / `WheelEvent`（`dx/dy/mods`）：`crates/rune-el/src/input/canvas_input.rs:80-145,525`；`El::on_scroll_offset` / `ScrollPos`：`crates/rune-el/src/el/layout_watch.rs:58,739`
- `Tx::scroll_to_instant`：`crates/rune-el/src/el/tx/scroll.rs:469`
- `Pixels::from_rgba` / `Pixels::new` / `size`：`crates/rune-image/src/pixels.rs:358,367,654`；`El::pixels` / `pixels_fit`：`crates/rune-el/src/el/visuals/image.rs:11,27`
- `rune::task::spawn`：`crates/rune-core/src/task.rs:166`（共享线程池）；`AppSpec::poll`：`crates/rune-host/src/app/spec.rs:46`
- `El::growth(GrowthSpec::default())`：`crates/rune-el/src/el/growth.rs:16`（`virtual_rows` 必须与 `.scroll(..)` 视口及 `.growth(..)` 同用）

**实测**

`virtual_grid_mounts_only_visible_rows_and_scrolls_over_10000_items`、`ctrl_wheel_zoom_keeps_top_item_and_clamps_to_2_10_columns`、`app_async_pipeline_drops_stale_and_superseded_thumb_results` 及 `thumbs::tests::*` 全绿：

- 1280×800、10,000 条、5 列：稳定后挂载卡片 25 张（最大 40 张，含 overscan）、挂载行 5–8 行、整棵元素树 191–259 个元素（远小于 10,000）；滚动到偏移 >1000pt 后 `card-0` 被卸载，最小挂载卡片索引 >0，元素树仍 <3000。多次跳转到不同偏移（1000…5000pt）挂载卡片始终 <600。
- 真实异步链路：`task::spawn` 生成缩略图 → `poll` 回写 → `thumbs.get(0).size() == (64, 48)`；滚动 360 帧过程中累计生成 555 张、缓存上限维持 300、逐出 255 张（见性能实测）。
- 过期丢弃：取消/重发同一 item 后旧 token 结果 `AcceptOutcome::Stale` 且不进入缓存，新 token 结果写入；单测覆盖 LRU 逐出顺序与 350 次加载后长度恒为 300。
- 缩放锚点：在 5 列时滚到第 100 行（顶部条目 500，偏移 `100 × pitch(5)`）；Ctrl+滚轮向上到 4 列后偏移变为 `125 × pitch(4)`，`card-500` 的 `y` 与 `grid-scroll` 顶部对齐（误差 <2px），顶部行 key 为 `grid-row-4-125`；再缩小到 6 列后 `card-500` 仍位于顶部行（`500/6=83` 行）；连续 Ctrl+滚轮夹取在 2 与 10 列，按钮 `zoom-in/zoom-out` 也遵守夹取；普通滚轮不改变列数。

**已知坑与规避**

1. **没有 `Pixels::replace`**：用 `Pixels::from_rgba` 构造新句柄；若需要复用 GPU 资源可评估 `ImageCache::rgba_into` / `Pixels::from_rgba_gpu_only`（本 spike 未验证 GPU-only 重载路径，见 `crates/rune-image/src/pixels.rs:388,418`）。
2. **默认 overscan 太大**：`virtual_rows` 默认 `overscan=2.0`（约 5 个视口），10 列时会挂载 300+ 张卡片，直接超过 LRU 300 且增加每帧成本；用 `.virtual_overscan(0.5, 0.25)` 收到约 2 个视口。另一个策略是缓存只保留可见项且 LRU 略大于最大可见数量。
3. **每张图到达都触发一次完整视图重建**：`poll` 每帧批量回收结果，只要本帧有任一结果写入就返回 `true`，视图（含虚拟列表闭包）重跑。实测滚动时 debug 构建会打印 `on_wheel ... committed the view on 6 of 7 frames of a scroll` 的性能提示（见 2.7）；后续真实实现应把缩略图结果批处理节流（例如每 2–4 帧或每 N 张合并提交）或对卡片用 `memo`/`Live` 缩小失效范围（注意 `Pixels` 变化本身要触发重绘）。
4. **行高估算必须等于实测高度**：如果 `estimated_row_height` 与行元素实际高度不一致，滚动偏移与 `zoom_anchor` 的换算会漂移；本实现把行距包含在行高内（`.h(pitch).pb(GRID_GAP)`）避免依赖虚拟列表的 gap 语义。
5. **`on_scroll_offset` 不要直接写 `&mut S`**：使用 `on_scroll_offset_state` 或闭包捕获 `Cell` 会在滚动时触发额外视图重建；本实现用 `Rc<ScrollProbe>` 的 `Cell` 零重建记录偏移。
6. **缩放换列必须同时换 `virtual_rows_version`**：行 key 含 `cols`，版本变化才会让虚拟列表重新对账；`tx.scroll_to_instant` 在 zoom 处理器内排队，在本次提交布局后生效。若连续每帧 zoom，debug 构建会提示“instant scroll moved ... each with a commit”，属预期（用户实际操作不会每帧缩放）。
7. **异步结果在 headless 测试里通常很快完成**：确定性过期测试通过同一 `thumb_tx` 通道注入指定 `token` 的消息，验证 `poll_thumbs` 的 token 校验；真实后台任务只用于验证链路能跑通。

### 2.3 模态弹窗与第二个共享状态窗口；尺寸记忆与工作区夹取 —— 可行

**实现**

- **模态弹窗**：`dialog_open` 为真时在主窗口根节点追加绝对定位遮罩 `modal-backdrop`（`.pin(0,0,0,0).center()`）与对话框 `tag-dialog`（`role("dialog")`, `label("标签选择")`, `.modal_tx(true, AppState::close_dialog)`, `.on_escape(close_dialog)`, `.focus_return("open-dialog")`）。
  - 初始焦点由对话框内“确定”按钮的 `.default_button().autofocus()` 获得；Enter 触发默认按钮；Esc 调 `close_dialog`；关闭后焦点归还 `open-dialog` 触发按钮。
  - 模态期间背景不可交互（点击坐标落在 `zoom-in` 上不会改变列数，而是点击遮罩关闭弹窗）；`accessibility_json()` 暴露 `"modal"` 状态。
- **尺寸记忆与夹取**：`dialog_sizes: HashMap<String,(f32,f32)>`（键 `"tagPicker"`，对应旧版 `dialogSizes` 键值；`"duplicateVideos"` 给查重窗口）。
  - 恢复保存值：`clamp_dialog_size` 复刻 `WindowSizeRules.TryClamp`：保存值非有限或 `<=0` → 使用默认 420×320；否则夹取到 `[最小 280×200, max(工作区, 最小)]`（工作区比最小还小时最小值优先）；默认值也夹取到工作区。
  - 拖拽对话框右下角 `dialog-grip`（`.pin(None,None,Some(0),Some(0))` + `on_drag`）：`Phase::Down` 记录起始尺寸/旧保存值；`Move` 用 `clamp_resized_size` 直接夹取到 `[最小, 工作区]` 并立即写回 `dialog_size` 与 `dialog_sizes`；`Up` 取消时恢复旧值。
  - 点击“确定”也会把当前尺寸写入 `dialog_sizes`；关闭后重新打开沿用记住的尺寸。
- **第二个窗口（共享同一 `AppState`）**：主窗口“查重窗口”按钮调用 `Tx::open_shared_window(SharedWindowSpec::new("duplicates", "FrameShelf · 查重（共享 AppState）", (w,h), second_window).min_size((320,240)).on_close(...))`，`w,h` 来自 `dialog_sizes["duplicateVideos"]` 经 `clamp_dialog_size`（最小 480×360、默认 720×520、最大工作区）夹取；窗口关闭时通过 `on_close` 清理 `second_window_open` / `second_window`。第二窗口视图 `second_window` 直接读写同一 `&AppState`；任一窗口修改后另一窗口下一帧自动重建。

**Rune API（源码依据）**

- 模态与焦点：`El::modal_tx`：`crates/rune-el/src/el/focus/modal.rs:77`；`El::on_escape`：`modal.rs:92`；`El::autofocus`：`crates/rune-el/src/el/focus.rs:669`；`El::focus_return`：`focus.rs:647`；`El::default_button`：`focus.rs:590`；`El::on_key_preview`：`focus.rs:293`
- 共享窗口：`Tx::open_shared_window`：`crates/rune-el/src/el/tx/window.rs:793`；`Tx::close_window`：`tx/window.rs:76`；`SharedWindowSpec`（`new/min_size/on_close`）：`crates/rune-host/src/window/spec/shared.rs:21,167,315`；`App::shared_window`：`crates/rune-host/src/app.rs:595`
- headless 多窗口：`Runtime::with_window`：`crates/rune-runtime/src/runtime/api/host_ext.rs:446`；`shared_window_keys`：`host_ext.rs:412`；`request_close_window`：`host_ext.rs:470`；`App::headless_runtime`：`crates/rune-host/src/app/headless.rs:25`
- 无障碍状态：`Runtime::accessibility_json`：`crates/rune-runtime/src/runtime/api/a11y.rs:137`；`Runtime::find` / `presented`：`crates/rune-runtime/src/runtime/api/elements.rs:34`、`crates/rune-runtime/src/runtime/elements/queries.rs:223`

**实测**

- `modal_dialog_opens_closes_traps_focus_and_returns_focus`、`dialog_size_is_clamped_to_work_area_remembered_and_draggable`、`second_window_shares_state_and_remembers_clamped_size` 全绿：
  - 打开弹窗后 `tag-dialog` 存在、`dialog-title` 存在、a11y JSON 含 `"modal"`、初始焦点为 `dialog-ok`；点击背景 `zoom-in` 坐标列数不变且弹窗关闭（外部点击关闭）；取消按钮关闭后焦点回到 `open-dialog`；Esc 关闭并归还焦点；Enter 触发默认按钮写入 `dialog_result = "已应用标签（弹窗尺寸 420×320）"`。
  - 保存值 `(NaN,-10)` → 默认 420×320；`(5000,5000)` → 夹到工作区 1280×800 且 `tag-dialog` 实际绘制尺寸 1280×800；`(50,40)` → 280×200；工作区 `(220,120)`（小于最小）→ 仍为 280×200；拖 `dialog-grip` `+80,+40` → 尺寸约 500×360 且 `dialog_sizes["tagPicker"]` 同步；关闭重开沿用；反向拖 `-900,-700` → 夹到最小 280×200（不会跳回默认 420×320）；`set_dialog_size(9000,9000)` → 1280×800。
  - 第二窗口：打开时 `shared_window_keys() == ["duplicates"]`、`with_window("duplicates", |w| w.viewport())` 对超大保存值 `(5000,5000)` 得到 `(1280,800)`，对记住值 `(600,450)` 得到 `(600,450)`；第二窗口显示 `主窗口当前选中：媒体 00001`，点击 `second-pick` 后主窗口 `state.selected == Some(1234)` 且 `preview-caption` 变为 `媒体 01235`；主窗口 `zoom-in` 后第二窗口 `second-counts` 出现 `每行 4 条`；`second-close` 按钮（`tx.close_window()`）关闭后窗口键清空、`second_window_open == false`、`last_action` 含 `查重窗口已关闭`；`request_close_window` 也能关闭重开的窗口。
- `--snap --scene modal` 截图确认弹窗、遮罩、中文文案与右下角拖拽手柄正常渲染。

**已知坑与规避**

1. **“保存值非法回退默认” ≠ “拖拽反向过头夹到最小”**：最初 `set_dialog_size` 复用 `clamp_dialog_size`，反向拖过头算出负宽高被当作“非法保存值”回退到默认 420×320，测试捕获了该跳变。已拆成 `clamp_dialog_size`（恢复设置，非法回退默认）与 `clamp_resized_size`（交互调整，直接夹取到最小/最大，非有限回退当前值），文档化并加单测。
2. 视图内显示尺寸用 `clamp_dialog_size(Some(s.dialog_size), 最小, (工作区与当前窗口尺寸的较小值), 默认)`，因此工作区/窗口变小时弹窗不会画到窗口外；记住值仍保留在 `dialog_sizes` 中。
3. 模态遮罩必须铺满根节点（`pin(0,0,0,0)`）并把 `.modal_tx/.on_escape/.focus_return` 挂在对话框本身；`autofocus` 要挂到希望初始聚焦的按钮上，否则模态会聚焦第一个 Tab 停靠点（此处会落到“取消”）。
4. 第二个窗口的尺寸在打开时传给 `SharedWindowSpec::new`；真实桌面上的工作区/多显示器位置仍需 `App::on_placement` / 显示器工作区 API 配合（本 spike 只用逻辑 `work_area` 状态模拟夹取，未接真实 `Display::work_area`）。
5. `dialog_sizes` 本 spike 用内存 `HashMap` 模拟旧版 `settings.json` 的 `dialogSizes`，未接入 JSON 持久化（Phase 1 设置服务负责）。

### 2.4 中文 `TextInput` 与 IME 组合态 —— 可行（真实候选框需人工验证）

**实现**

- 搜索框 `search-input` 与重命名输入框 `rename-input` 均为 `text_input(&TextEdit, type_::BODY).single_line()`，绑定 `on_edit(|s| &mut s.search_edit / s.rename_edit)`、`on_input_change`（记录 `Tx::input_cause()`）、`on_submit`。
  - 搜索：Enter 调 `submit_search()` 写入 `search_submitted` 与 `last_action`，并 `thumbs.cancel_all()` 模拟筛选变化作废旧缩略图请求；Esc 采用 Rune 文本框默认行为——**第一次 Esc 让输入框失焦并消费该键**，第二次 Esc 才落到 `AppSpec::on_key`。
  - 重命名：浏览区 F2 或右键菜单“重命名”打开重命名条（`rename-bar`，输入框 `.autofocus()`，`tx.focus("rename-input", true)`）；Enter `commit_rename`（空名取消，否则写 `names` 并更新卡片/预览/状态栏）并归还焦点到 `pane-center`；Esc 由输入框自身的 `.on_key_preview` 捕获（`if ev.key == Key::Escape { s.cancel_rename(tx); true }`）取消重命名。
- **IME 组合态**：
  - 输入法事件通过 `Runtime::ime(Ime::Preedit(text, cursor_range, clauses))` / `Ime::Commit(text)` 送入；`TextEdit` 模型文本在 `Preedit` 阶段不改变（组合文本只用于显示），`Commit` 后写入模型并触发 `on_input_change`，`Tx::input_cause()` 为 `InputCause::ImeCommit`。
  - Rune 暴露的组合态读取 API：`Runtime::focused_preedit() -> Option<(&str, Option<(usize,usize)>)>`（当前组合文本与光标字节区间）、`Runtime::ime_area() -> Option<[f32;4]>`（窗口坐标下的光标/组合区矩形，用于候选框定位）；没有找到按控件触发的独立 `on_input_composition` 回调；`on_input_change` 只在文本变化（含 IME Commit）后触发，`on_input_selection` 只在选区和光标变化后触发。
  - **组合态守卫**（源码 `crates/rune-runtime/src/runtime/input/keys.rs:133-136` + `key_releases.rs:11-13`）：当聚焦文本框处于组合态时，`Enter` / `Escape` 直接判为输入法键并 `Handled`，**不会**进入 `on_key_preview`、`on_input_key`、提交、失焦、默认按钮或窗口 `on_key`。实测 headless 中组合态按 Esc/Enter 后 `rename_target` 仍为 `Some(0)`、`names` 未变、`preedit` 仍在（headless 不会自动结束组合，需显式发送 `Ime::Preedit("", None, Vec::new())` 或 `Commit` 模拟输入法结束组合）；组合结束后 Esc 才触发 `on_key_preview` 取消重命名。
- 中文字形渲染：Rune 默认字体（Inter）不含中文时自动回退到系统字体（`--tree` 中中文文本节点的 `textStyle.family` 显示为 `Microsoft YaHei`），`--snap` 截图中中文标题、按钮、卡片标签、弹窗、重命名输入框均无缺字/豆腐块。

**Rune API（源码依据）**

- `text_input`：`crates/rune-el/src/el/input.rs:99`；`El::on_edit`：`crates/rune-el/src/el/text/selection/field.rs:162`；`El::on_submit`：`field.rs:188`；`El::on_input_change`：`crates/rune-el/src/el/input.rs:309`（`[input_cb0(change)]`）；`El::placeholder`：`field.rs:74`；`El::single_line`：`crates/rune-el/src/el/text/wrap.rs:467`
- `TextEdit`：`crates/rune-edit/src/lib.rs:97-169`（`text/anchor/focus/focused` 公有字段）；`Ime`：`crates/rune-edit/src/ime.rs:12-30`（`Preedit/Commit/Select/Enabled/Disabled`）
- `Runtime::ime` / `finish_composition` / `ime_area` / `focused_preedit`：`crates/rune-runtime/src/runtime/input/api.rs:308,314,341,361`；`Tx::input_cause`：`crates/rune-el/src/el/tx/keys.rs:191`；`InputCause`：`tx/keys.rs:15-41`
- 组合态按键守卫：`crates/rune-runtime/src/runtime/input/keys.rs:133-136,153`；`is_ime_key`：`crates/rune-runtime/src/runtime/input/key_releases.rs:11-13`
- 其他相关：`El::ime_cursor`（自绘编辑器使用）：`crates/rune-el/src/el/layout/pointer.rs:111`；`El::max_len`：`input.rs:189`

**实测**

- `chinese_text_input_search_rename_enter_esc_and_ime_composition`、`ime_composition_guard_routes_enter_and_escape_to_the_input_method` 通过：
  - 点击搜索框 → `Key::Text("海边")` 后模型与元素树文本均为 `海边`（元素树 `text` 字段包含中文）；`Ime::Preedit("日落", Some((6,6)))` 后 `focused_preedit() == Some(("日落", Some((6,6))))`、模型仍为 `海边`、`ime_area()` 位于搜索框矩形内；`Ime::Commit("日落")` 后模型为 `海边日落`、`input_causes` 含 `ImeCommit`；Enter 后 `search_submitted == Some("海边日落")`。
  - 搜索框 Esc：`has_focus()` 变 `false`，`app_keys` 为空；再按 Esc 才出现 `app_keys == ["Esc"]`。
  - 重命名：F2 后焦点为 `rename-input`、初值 `媒体 00001`；输入框内 `Ctrl+A`（`Key::Command('a')` + `Ctrl`）只全选文本（`all_selected == false`）；`Ime::Commit("临时名字")` 后 Esc 取消、原名保留、焦点回到 `pane-center`；再次 F2 → Ctrl+A → `Ime::Commit("新的名字")` → Enter 提交，`item_name(0) == "新的名字"`。
  - 组合态：Preedit 激活时 Esc/Enter 均未取消/提交重命名，`focused_preedit()` 仍为 `Some`；Preedit 置空后 Esc 正常取消；提交组合后 `rename_edit.text == "新的名字"`，Enter 提交成功。
- `--snap --scene search` / `--scene rename` 截图确认中文渲染正常；搜索框、重命名输入框和按钮文案完整。

**已知坑与规避**

1. **`text_input` 默认多行**：必须 `.single_line()`，否则回车/换行行为按多行段落处理（虽然普通 Return 在段落里也会调 `on_submit`，但单行语义更明确）。
2. **Esc 默认先失焦**：聚焦文本框的第一次 Esc 是文本框自身的 blur（源码行为见 `crates/rune-el/src/el/focus.rs:240-243` 文档和 `tests/integration/popup_menu.rs:94-101`），要“Esc 取消重命名”需在输入框上用 `.on_key_preview`/`.on_input_key` 先消费；但不能所以绕过 IME 守卫——Rune 在进入 `on_key_preview` 前已把组合态的 Enter/Esc 交给输入法。
3. **Headless 组合态不会自动结束**：`Runtime::ime(Ime::Preedit(...))` 只设置组合，headless 中按 Esc/Enter 被吞后组合仍在；测试/脚本要显式发送 `Preedit("")` 或 `Commit(...)` 模拟真实 OS 输入法的取消/提交。
4. **没有 per-field composition 回调**：只能用 `Runtime::focused_preedit()` / `ime_area()` 读取状态；`on_input_change` 的 `InputCause::ImeCommit` 覆盖提交时刻；若需要组合开始/更新事件做自定义 UI，需考虑用 `App::on_ime`（应用级自定义编辑器/`El::ime_cursor`，`SharedWindowSpec::on_ime` 也可用）或评估后续补丁，本 spike 未验证 `App::on_ime`。
5. **真实 Windows IMM32 候选窗位置**：`ime_area()` 提供窗口坐标矩形，但 wgpu/DX12 窗口与 Win32 IME 候选框在实际多显示器/DPI/拖动窗口下的视觉位置需要人工用系统输入法验证（见第 4 节）。

### 2.5 右键菜单 —— 可行（原生弹出显示需人工确认）

**实现**

- 卡片 `.on_secondary_press(|s, press, tx| { s.select_item(idx); s.open_card_menu(idx, press, tx); })` 内构造 `PopupMenu::new().item(PopupItem::new("open", "打开")).item(PopupItem::new("rename", "重命名")).item(PopupItem::new("duplicate", "创建副本").enabled(false)).separator().item(PopupItem::new("delete", "移到回收站").destructive(true))`，调用 `tx.popup_menu(menu, press, move |s, picked, tx| ...)`；锚点使用 `PointerPress`（`impl From<PointerPress> for PopupAnchor`，`Point(x,y)`）。
- 回调处理：`Some("open")` / `Some("rename")`（打开重命名输入框）/ `Some("delete")`（记录删除）/ `None`（取消）。
- 同一个 `Tx::popup_menu` 也用于 `speed-combo` 下拉框：`PopupMenu::picker([("0","原始质量"),("1","平衡"),("2","省空间")], selected)` 锚定到元素 key `"speed-combo"`，`selected_id()` 为当前项。

**Rune API（源码依据）**

- `Tx::popup_menu`：`crates/rune-el/src/popup_menu/mod.rs:98`；`PopupAnchor`：`mod.rs:18`；`El::on_secondary_press`：`crates/rune-el/src/el/handlers/press_drag.rs:181`；`PopupMenu` / `PopupItem` / `PopupEntry`：`crates/rune-el/src/popup_menu/menu.rs:11,129,145`；`PopupMenu::picker`：`menu.rs:169`；`PopupItem::{enabled,checked,destructive,key_equivalent,access_key,badge}`：`menu.rs:27-57`
- `Runtime::popup_menu() -> Option<&PopupMenu>`：`crates/rune-runtime/src/runtime/input/api/surfaces.rs:174`；`Runtime::resolve_popup(picked) -> Result<(), PopupMenuError>`：`surfaces.rs:193`；`PopupMenuError::{NotOpen,UnknownItem,Disabled}`：`crates/rune-el/src/popup_menu/mod.rs:31-45`
- 平台支持与回退：`rune::popup_menu_supported()`（`crates/rune-el/src/popup_menu/mod.rs` 重导出 / `crates/rune-shell/src/popup_menu/mod.rs:72`）；`App::in_window_popup_menus(false)` 默认走 Windows 原生菜单（`crates/rune-host/src/app/config.rs:50` 附近文档）

**实测**

`context_menu_and_picker_popup_via_tx_popup_menu` 通过：

- 右键 `card-0` → `rt.popup_menu()` 返回的条目顺序/标题/启用状态完全匹配：`["item:open:打开:true", "item:rename:重命名:true", "item:duplicate:创建副本:false", "sep", "item:delete:移到回收站:true"]`，且右键同时选中 `card-0`。
- `resolve_popup(Some("duplicate"))` 返回 `Err(PopupMenuError::Disabled("duplicate"))`；`resolve_popup(Some("rename"))` 下一帧回调执行，`rename_target == Some(0)` 且 `rename-input` 挂载；`resolve_popup(None)` 回调收到 `None`，`last_action == "菜单已取消"` 且菜单关闭；右键 `card-3` 选择 `delete` 后 `deleted == [3]`。
- 点击 `speed-combo` 弹出 picker：`selected_id() == Some("0")`、3 个条目；`resolve_popup(Some("2"))` 后 `speed_choice == 2`、`last_action` 含 `省空间`。

**已知坑与规避**

1. 菜单 id 在整个菜单（含子菜单）必须唯一且非空，否则 `Request::validate` 会报错（源码 `menu.rs:255-267`）；本实现 id 唯一。
2. 右键菜单锚点：`El::on_secondary_press` 给出 `PointerPress`（窗口坐标），直接传给 `tx.popup_menu` 即可作为 `PopupAnchor::Point`；锚到元素则用元素 key（`PopupAnchor::Key`），picker 会按 `selected` 项覆盖锚点。
3. headless 下菜单不会真正绘制原生窗口，需要 `resolve_popup` 驱动；真实 Windows 原生菜单的显示、中文菜单项字体、DPI、点击/键盘取消需实机确认（见第 4 节）。若原生菜单不可用或需要与应用内主题一致，可用 `App::in_window_popup_menus(true)` 或 rune-kit `Menu::from_popup_menu` 自绘（未在 spike 验证）。

### 2.6 键盘路由 —— 可行

**实现**

- 浏览区 `pane-center`（`.focusable(true).on_key(handle_browser_key)`）：聚焦时处理 `Left/Right/Up/Down/Home/End/PageUp/PageDown`（网格导航，上下移动 `cols`、翻页 `cols*5`）、`Delete`、`F2`（打开重命名）、`Ctrl+A`（全选 10,000 项）、`Ctrl+M`、`Enter`（打开）、`Esc`（若有重命名先取消，否则清除选择），返回 `true` 消费；处理器开头 `if tx.text_focused() { return false; }` 保证输入框聚焦时绝不抢键。
- 预览区 `pane-right-top`（`.focusable(true).on_key(handle_preview_key)`）：仅在 `playing == true` 时处理 `Left/Right`（位置 ∓5 秒，下限 0）、`Up/Down`（音量 ±5，夹取 0–100）、`[` / `]`（倍速档位切换）；同样有 `tx.text_focused()` 守卫，并防御性检查 `tx.focused()` 不是 `volume-slider` / `speed-combo`。
- 滑块 `volume-slider`（`role("slider")` + `.range_value(5,0,10).range_step(1).on_step(...)`）：Rune 内置 `on_step` 让 Left/Down 传 -1、Right/Up 传 +1、PageDown/PageUp 传 ±10，自动成为可聚焦控件；实测方向键只改滑块值、焦点留在滑块、预览处理器收不到这些键。
- 下拉框 `speed-combo`（`role("combobox")` + `.focusable(true).on_key(handle_combo_key)`）：Up/Down 切换 `speed_choice` 并消费，焦点留在下拉框；鼠标点击通过 `on_press` 打开 `PopupMenu::picker`（键盘 Enter/Space 打开未额外绑定，后续可按需加）。
- 窗口级回退 `AppSpec::on_key = Some(app_on_key)`：只记录 `app_keys` 与 `last_action`；任何被聚焦控件或页面处理器消费的键都不会到达它。测试通过 `app_keys / browser_keys / preview_keys / slider_keys / combo_keys` 记录各层实际收到的键。

**Rune API（源码依据）**

- `El::on_key`：`crates/rune-el/src/el/focus.rs:245`；`El::on_key_preview`：`focus.rs:293`；`El::focusable`：`focus.rs:753`；`El::on_step`：`focus.rs:801`；`El::on_step_limit`：`focus.rs:631`；`El::focus_on_press` / `El::keyboard_focus_only`：`focus.rs:313-317`
- `Tx::focus` / `blur`：`crates/rune-el/src/el/tx/focus.rs:51,42`；`Tx::focused` / `text_focused`：`crates/rune-el/src/el/tx/keys.rs:236,272`；`Tx::key_repeat`：`tx/keys.rs:48`
- `Key` / `KeyEvent` / `Mods`（`Mods::CTRL` 等）：`crates/rune-core/src/keys.rs:103-165,305-382,468-471`；`KeyEvent::is_command` / `edit_command`：`keys.rs:477,510`
- `AppSpec::on_key`：`crates/rune-host/src/app/spec.rs:41`；`Runtime::key` / `key_up`：`crates/rune-runtime/src/runtime/input/api.rs:303,207`；`Runtime::presented_focus_key`：`crates/rune-runtime/src/runtime/api/elements.rs:439`

**实测**

`keyboard_routing_text_input_browser_focus_and_window_fallback`、`keyboard_routing_preview_slider_and_combobox_do_not_steal_or_drop_arrows` 通过：

- 搜索框聚焦：`Left/Home/Right` 只移动 `TextEdit.focus`（`"甲乙丙"` 长度 9→8→0→3），`selected` 不变，`browser_keys/preview_keys/app_keys` 全空；输入框内 `Command('a')+Ctrl` 只把 `anchor/focus` 设为 0/9，`all_selected == false`；第一次 Esc 失焦，第二次 Esc 才进入 `app_keys == ["Esc"]`。
- 浏览区聚焦：`Right → 1`、`Down → 6`、`Left → 5`、`Up → 0`；`Delete` 记录 `deleted == [0]`；`Enter` 置 `last_action="打开 #0"`；`Home/End` 到 0/9999；`Ctrl+A` 置 `all_selected == true` 且 `last_action="全选 10000 项"`；`Esc` 清空选择并记录 `"清除选择"`；`app_keys` 为空；`browser_keys` 记录 `Right/Delete/Enter/Command(a)/Esc` 等；F2 后焦点进入 `rename-input`，此时方向键不再移动浏览区选中项。
- 预览区聚焦：`Right/Left` 位置 `30→35→30`，`Up/Down` 音量 `50→55→50`，`[`/`]` 倍速 `1.0×→0.75×→1.0×`；`preview_keys == ["Right","Left","Up","Down","Text([)","Text(])"]`；`browser_keys/app_keys` 为空。
- 滑块聚焦：`Right → +1`、`Left → 原值`、`Up → +1`、`Down → 原值`（`slider_keys.len()==4`），焦点仍在 `volume-slider`，`preview_position/preview_volume` 不变，`preview_keys` 长度不变，`app_keys` 为空。
- 下拉框聚焦：`Down/Up` 切换 `speed_choice` 且焦点仍在 `speed-combo`，预览音量不变、`preview_keys` 不变、`combo_keys.len()==2`、`app_keys` 为空。
- 无焦点时：`tx.blur()` 后按 `F5`/`Right` 落到 `app_keys`（`["F5"]` / `["Right"]`），预览快捷键不生效。

**已知坑与规避**

1. **`Ctrl+A` 的键形态**：Windows 宿主/headless 脚本可能送 `Key::Command('a')` 也可能送 `Key::Text("a")+Mods::CTRL`；页面处理器要同时接受（`Command('a')` 或 `mods.ctrl/cmd` 的单字符 `"a"`）。测试用 `Key::Command('a') + Mods::CTRL`（`key_label` 记为 `"Ctrl+Command(a)"`/`"Command(a)"`）。在文本框内 Rune 已把 `Key::Command('a')` 当作编辑命令全选文本，不会冒泡到页面处理器。
2. **所有窗口级/页面级 `&mut AppState` 按键处理器都应先查 `tx.text_focused()`**；浏览器/预览处理器还要对 `tx.focused()` 做白名单/排除判断，避免输入框或控件焦点被抢。页面快捷键优先挂在具备 `focusable(true)` 的区域元素上，而不是全局 `on_key_preview`，这样“浏览区/预览区聚焦才有快捷键”的路由天然成立。
3. **滑块用 `El::on_step` 而不是手写 `on_key`**：内置实现已覆盖重复、Home/End（可配 `on_step_limit`）、无障碍 Increment/Decrement 动作（`--tree` 中滑块带 `focus/increment/decrement/set-value` 动作，见 2.7 截取的 `--tree` 输出）；手写 `on_key` 容易与焦点导航/无障碍动作不一致。
4. 预览区只在 `playing` 为真时接管方向键；关闭播放模式（按钮 `play-toggle`）后方向键不再被预览区处理。
5. 初次进入浏览区需要点击或 `tx.focus("pane-center", true)` 让区域获得焦点；Rune 默认不在首帧自动聚焦普通区域。

### 2.7 性能：10,000 条目滚动/缩放单帧耗时与内存量级 —— 可行

**测量方法**

- `spikes/rune-ui/src/bin/perf.rs`：`App::headless_runtime(1280×800)` 启动假浏览界面，等待可见缩略图预热（后台任务 + `poll`），然后：
  - **滚动**：360 帧，每帧一次 `rt.wheel(gx, gy, -(40 + (f%4)*16))`（向下持续滚动约 23,040 pt，跨约 108 行/540 条目）+ `rt.frame(1/60)`，记录从 wheel 到 frame 返回的墙钟时间；
  - **缩放**：先跳转到第 80 行，30 帧交替发送 `WheelEvent::new(0, ±100).mods(Mods::CTRL)` + `rt.frame`，列数在 5↔4 间往返；
  - 记录 `rt.stats.layout_nodes`、`rt.elements().len()`、`card-*` 挂载数量、缩略图缓存/逐出统计；
  - `--pause-ms` 在输出 `PEAK_READY` 后暂停，供外部 PowerShell `Get-Process` 采样工作集/私有内存。

**实测输入/输出**

1) release 构建（`cargo build --release --bins` 在独立 target 下首次约 6 分 25 秒）运行 `target\release\rune-ui-perf.exe --pause-ms 3000`，外部 PowerShell `Start-Process` + `Get-Process` 在输出 `PEAK_READY` 时采样进程内存：

```text
sample WorkingSet64_MB=39.8 PrivateMemorySize64_MB=21.3 PeakWorkingSet64_MB=39.8 Handles=134
profile=release window=1280x800 scale=1.0 items=10000 cols=5
first_frame_ms=25.816 warm_frames=1 warm_thumbs=20 spawned=20 pending=0
initial mounted_cards=25 mounted_rows=5 elements=191 layout_nodes=191 ratios: left=0.2006 right=0.2932 cols=5
scroll frames=360 avg_ms=0.516 p50_ms=0.267 p95_ms=1.178 max_ms=2.226 max_mounted_cards=40 max_mounted_rows=8 max_elements=259 offset_before=0.0 offset_after=23040.0 settle_frames=1 settle_ms=0.0
scroll_thumbs loaded=300 accepted=555 evicted=255 spawned=555 stale_dropped=0 stale_pending_dropped=0 pending=0
zoom frames=30 avg_ms=1.907 p50_ms=1.856 p95_ms=2.239 max_ms=2.286 cols_after=5 max_mounted_cards=35 offset_after=17120.0 zoom_actions=30
final cache_thumbs=300 cache_cap=300 cache_rgba_bytes=3686400 evicted=255 stale_dropped=0 layout_nodes=228 elements=228
```

- 摘要：release headless 下滚动 360 帧平均 0.516 ms/帧（p50 0.267 ms、p95 1.178 ms、最大 2.226 ms）；Ctrl+滚轮缩放 30 帧平均 1.907 ms/帧（p95 2.239 ms、最大 2.286 ms）；首帧（冷启动建树+布局+字体/图集）25.8 ms。
- 只挂载可见行：滚动过程中挂载卡片 25→40 张（5–8 行）、元素树 191→259 个元素、`layout_nodes` 191–228；缩略图连续加载 555 张，LRU 缓存始终保持 300 张、逐出 255 张（`cache_rgba_bytes=3,686,400` ≈ 3.5 MiB，仅 RGBA 字节，不含 Rune `Pixels`/GPU 图集开销）。
- 进程内存量级：headless 性能进程在工作集峰值约 39.8 MB、私有内存 21.3 MB；真实 release 窗口空载运行 3.5 秒后工作集 124.4 MB、私有内存 205.5 MB（包含 Rune 默认 features 的完整运行时/GPU/字体等，属于整窗基线，不是纯网格开销）；debug 真实窗口 170.1 MB/183.7 MB。
- 注意：release 构建关闭了 Rune 的 debug 性能提示；同一程序在 debug 构建运行会打印 `poll` / `on_wheel` / `scroll_to_instant` 的性能提示（见下），这是定位优化点的重要信号。

2) debug 构建（`target\debug\rune-ui-perf.exe --pause-ms 2000`，采样时机器同时在做 release 编译，数值仅供参考）：

```text
sample WorkingSet64_MB=60.3 PrivateMemorySize64_MB=22.1 PeakWorkingSet64_MB=60.3 Handles=136
profile=debug window=1280x800 scale=1.0 items=10000 cols=5
first_frame_ms=504.394 warm_frames=1 warm_thumbs=20 spawned=20 pending=0
initial mounted_cards=25 mounted_rows=5 elements=191 layout_nodes=191 ratios: left=0.2006 right=0.2932 cols=5
scroll frames=360 avg_ms=17.621 p50_ms=14.972 p95_ms=38.223 max_ms=65.477 max_mounted_cards=40 max_mounted_rows=8 max_elements=259 offset_before=0.0 offset_after=23040.0 settle_frames=1 settle_ms=0.4
scroll_thumbs loaded=300 accepted=555 evicted=255 spawned=555 stale_dropped=0 stale_pending_dropped=0 pending=0
zoom frames=30 avg_ms=20.040 p50_ms=19.497 p95_ms=23.348 max_ms=31.450 cols_after=5 max_mounted_cards=35 offset_after=17120.0 zoom_actions=30
final cache_thumbs=300 cache_cap=300 cache_rgba_bytes=3686400 evicted=255 stale_dropped=0 layout_nodes=228 elements=228
--- stderr ---
rune: `poll` returned true and committed the view on 6 of 21 frames of a scroll: return true only when visible state changed; to act on where a scroll stops, wait until it has been still a moment (`Tx::wake_after`), and follow it frame by frame with `El::on_scroll_offset` and live values. (debug builds only; RUNE_PERF_WARN=0 silences)
rune: `on_wheel` on "" committed the view on 6 of 7 frames of a scroll: when the handler only moves live values or bookkeeping, say `Tx::live_only` (`on_layout` and `on_drawn_layout` take one in their `_tx` forms). (debug builds only; RUNE_PERF_WARN=0 silences)
rune: an instant scroll (`Tx::scroll_to_instant`, `scroll_to_y`, `scroll_key_to`) moved "grid-scroll" on 8 frames in a row, each with a commit: an app stepping its own glide this way runs the view every frame; glide with `Tx::scroll_to_with(key, x, y, spring)`, which runs on Rune's clock with no commits. (debug builds only; RUNE_PERF_WARN=0 silences)
```

- debug 数值随机器负载波动较大（未做 release 编译占用时另一轮滚动约 7.7–19.7 ms/帧、缩放约 20–66 ms/帧），只用于判断瓶颈方向：主要成本来自 debug 代码生成 + 每帧有缩略图到达时整树重建 + 缩放换列重排行。release 实测已远低于 16.67 ms 的 60fps 预算（滚动 p95 1.18 ms、缩放 p95 2.24 ms）。
- 上述 `poll` 提示对应的正是 2.2 的坑 3：本 spike 为了让加载完成的缩略图立即显示，`poll` 在任一结果写入时返回 `true`；`on_wheel` 提示来自 `on_visible_rows` 的簿记与缩略图请求（可把轮询/簿记合并或降低提交频率）；`scroll_to_instant` 提示仅在缩放处理器调用（本基准每帧都缩放，实际用户不会每帧缩放）。
- 真实窗口 vs headless：headless 只覆盖 CPU 侧的提交/布局/实例生成，不包含窗口 swapchain 呈现与 vsync；真实窗口 GPU 帧率、VRAM 占用需人工/后续用真实窗口 `--trace` 或 GPU 工具测量。

## 3. 已知坑与规避方式汇总

1. **比例拖拽负值回退**：旧版 `Normalize` 对非正数回退默认，拖拽换算需先把拖拽侧钳到 `MIN_SIDE` 再归一化。
2. **`Drag::dx/dy` 是累计位移**：用 `Down` 时保存的起始值 + `d.dx`，不要逐帧增量累加；取消时用 `data_rect` 恢复。
3. **`Pixels::replace` 不存在**：使用 `Pixels::from_rgba`（或评估 `from_rgba_gpu_only`/`from_shared`/`ImageCache::rgba_into`）。
4. **`virtual_rows` 默认 overscan 2.0**：约挂载 5 个视口，10 列时卡片数可超过 LRU 300；用 `.virtual_overscan(0.5, 0.25)` 并按可见行发请求。
5. **每帧 `poll` 返回 `true` 触发整树重建**：缩略图流式到达时每帧都可能重跑视图（debug 构建打印性能提示）；真实实现要批量/节流或缩小失效范围。
6. **虚拟行高估算要等于实测高度**：本实现把行距放进行高（`.h(pitch).pb(gap)`），保证滚动偏移与缩放锚点换算无漂移；换列时更新 `virtual_rows_version(cols)` 并用 `tx.scroll_to_instant` 把顶部条目所在新行滚回顶部。
7. **`on_scroll_offset` 不要写 `&mut S`**：用 `Rc<Cell>` 探针记录，避免滚动每帧重建视图。
8. **恢复保存尺寸与交互拖拽尺寸语义不同**：`clamp_dialog_size`（非法回退默认）vs `clamp_resized_size`（反向拖过头夹到最小）。
9. **模态初始焦点**：需要 `autofocus()` 指定初始焦点，否则落到第一个 Tab 停靠点；`modal_tx + on_escape + focus_return` 放在对话框元素上。
10. **输入框 Esc 默认先失焦**：要自定义“Esc 取消”用 `on_key_preview`；组合态下 Rune 在进入 `on_key_preview` 前吞掉 Enter/Esc（IME 守卫），headless 需显式结束组合。
11. **`text_input` 默认多行**：单行输入用 `.single_line()`。
12. **`Ctrl+A` 两种键形态**：页面处理器兼容 `Key::Command('a')` 与 `Key::Text("a")+Mods::CTRL`；输入框聚焦时它归文本框全选。
13. **第二窗口 headless 驱动**：用 `App::new(spec).headless_runtime(..)` + `SharedWindowSpec` + `Tx::open_shared_window`，再通过 `Runtime::with_window("duplicates", ..)` 驱动；`Runtime::new` 不挂载共享窗口宿主。
14. **headless `--snap`/`--tree` 在 debug 构建开箱可用**：截图依赖真实 GPU（本机 RTX 3060 Dx12 成功）；中文回退到 `Microsoft YaHei`；`--tree` 是 UI 树 JSON（含 a11y 角色/状态/几何），不是简单的 `elements()` 列表。

## 4. 需人工验证项（未自动化，勿视为已验证）

1. **真实中文输入法（微软拼音等）与候选框定位**
   - 步骤：`cargo run --bin rune-ui-spike` 启动窗口 → 点击顶部搜索框 → 切换系统中文输入法（Win+Space）→ 输入拼音 `nihao`：确认组合串（preedit）带下划线显示在输入框内、候选框出现在光标附近且不遮挡文字、窗口移动/缩放/改变 DPI 后候选框仍跟随光标、多显示器副屏位置正确；按空格/数字选词后 `search-input` 显示中文并可 Enter 提交；组合中按 Esc 只取消组合、不关闭窗口/不取消正在进行的重命名；重命名输入框（F2 或右键卡片→重命名）重复同样检查；在模态弹窗输入框（本 spike 弹窗无输入框，可在后续补充）验证模态焦点下 IME 可用。观察搜索框/重命名框在 100%/150%/200% 缩放下候选框位置是否与 `Runtime::ime_area()` 一致。
2. **原生右键菜单显示**
   - 步骤：真实窗口右键任意卡片，确认原生菜单在鼠标处弹出、中文项（打开/重命名/创建副本（禁用）/移到回收站）渲染清晰、点击“重命名”打开重命名条、Esc 或点击别处取消、禁用项不可点；下拉框 `输出质量` 点击弹出 3 项 picker 并选中。若 Windows 原生菜单与预期不符，记录并评估 `App::in_window_popup_menus(true)` / rune-kit 自绘菜单。
3. **第二个窗口真实桌面行为**
   - 步骤：真实窗口点击“查重窗口”，确认第二个原生窗口打开并与主窗口共享选中项/缩放（在主窗口点另一张卡片、按缩放按钮/滚轮，观察查重窗口文本实时变化）；在第二窗口点“选中 #1234”观察主窗口预览更新；拖动移动两窗口、关闭第二窗口后重开尺寸保持；在 100%/150%/200% 缩放与多显示器下确认工作区夹取（本 spike 的 `work_area` 目前是逻辑常量 1280×800，真实实现需接 `Display::work_area`/`WindowPlacement`）。
4. **真实窗口中的拖拽与缩放**
   - 步骤：用鼠标拖 4 条分隔条（含拖过最小/最大约束）、缩放窗口、Ctrl+滚轮缩放网格（每行 2–10 与顶部条目保持），观察是否流畅、无动画抖动/焦点错乱；关闭重开（后续接入 settings.json）确认比例恢复。
5. **真实窗口下的 GPU 帧率与内存**
   - 本节性能数据来自 headless Runtime（CPU 提交/布局/实例生成）与真实窗口空闲内存采样；真实窗口 swapchain/vsync 下的 GPU 帧时间、VRAM/图集占用（尤其缩略图 300 张上传后）需用真实窗口 + GPU 分析工具/`--trace` 等实测。
6. **真实窗口焦点/键盘细节**
   - 点击浏览区空白/卡片/预览区空白是否按预期聚焦区域（headless 用 `tx.focus` 验证路由，真实鼠标点击命中可能需要微调）；真实键盘的 Ctrl+A/Ctrl+M/方括号键布局、Tab 顺序、模态焦点限制与归还。
7. **`--snap` 场景列表与产物**
   - 目前 `thumbs/modal/search/rename` 场景截图已人工查看确认中文渲染；`modal-remembered/scrolled/default` 场景未逐一截图，可按需补看。

## 5. 结论与后续建议

- Spike 1 的 7 项能力在固定 revision 上全部**可行**；关键风险点（虚拟化滚动时只挂载可见行、缩放保持顶部条目、中文文本渲染/IME 组合态守卫、弹窗尺寸夹取、共享状态第二窗口、键盘焦点路由）均有 headless 测试与实际截图支撑。
- 迁入 `crates/` 时建议：
  - 把 `ratios.rs` 的纯规则与旧版规则测试迁移到 `frameshelf-core`/`frameshelf-ui` 的规则模块；
  - 把 `ThumbStore` 的 token/LRU 逻辑与真实解码任务（Shell/ffmpeg/Skia）解耦，接入 `AppHandle::update_if` 时仍要保留过期 token 校验与批量节流；
  - 缩略图流式回写避免每张图都触发整树重建（评估 `memo`/`Live`/批量提交）；
  - 真实工作区尺寸改由 Rune 显示器 API/`WindowPlacement` 提供，`dialogSizes` 接入 `settings.json` 兼容读写；
  - 在 Phase 1 早期安排一次真实输入法候选框 + 原生右键菜单的人工验收，必要时评估 `App::in_window_popup_menus` 或 `App::on_ime` 自定义编辑器方案。
