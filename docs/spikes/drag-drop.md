# Spike 5：拖放与置顶时序（Rune）

> 日期：2026-12-19
> 代码：`spikes/drag-drop/`（独立 Cargo workspace，`edition = "2024"`，空 `[workspace]` 表，不是根 workspace 成员）
> Rune 固定 revision：`60cc4d6173295bc40ed772d48fe60587ee4b1669`（`rune = { git = "https://github.com/anomalyco/rune", rev = "...", features = ["native-file-dialog"] }`，无 `[patch.crates-io]`；启用 `native-file-dialog` 的原因见 §6.1）
> 参考旧版：`legacy/wpf/src/FrameShelf.App/ViewModels/BrowseDropRules.cs`、`Models/MediaFormats.cs`、`Helpers/WindowActivation.cs`、`Views/BrowseView.xaml.cs:247-325`、`Services/ImportService.cs`

## 1. 结论一览

| 能力 | 结论 | 实测依据 |
| --- | --- | --- |
| 浏览区投放：`El::on_drop_files` / `El::accepts_drag` / `El::on_drop_hover` 接收拖入文件与文件夹 | **可行** | `cargo test`（5 单元 + 7 headless 集成）全通过；headless 快照 `hover.png`、`rejected.png` |
| 拖入时高亮覆盖层（以及拒绝态覆盖层） | **可行** | headless `hover.png` / `rejected.png`；实机 `real/02-hover-target-auto.png` |
| 松开后加入「导入窗口」列表：文件作为单个条目、文件夹保留子目录结构 | **可行** | headless `import.png`、`import-tree.json`；实机 `real/03-after-drop-target-auto.png` |
| 过滤规则保持旧版 `BrowseDropRules` / `MediaFormats` 语义 | **可行** | 单元测试 4 条 + headless 集成测试；实测混合拖放 4 路径 -> 2 接收 / 2 过滤 |
| Drop 回调立即返回，下一轮消息循环提窗并打开导入窗口 | **可行** | headless 时序断言（投放帧未扫描未开窗，下一帧只执行一次）；实机回调 `body_us=520`，延迟约 20 ms 后在 `deferred_turn` 完成提窗+开窗 |
| Drop 后主窗口确实到前台 | **可行**（Rune API 单独可用，Win32 兜底也已单独验证；建议保留两者） | 实机 `auto`/`rune`/`win32` 三种模式 `foreground_is_target=true`；`auto` 日志记录 `fg_before=source(0x30cea) -> fg_after=self(0x16096e)` |
| 原生打开文件 / 打开文件夹对话框 | **可行但有坑**：必须启用 Rune 的 `native-file-dialog` feature（不在默认 features 内），否则回调收到 `Err("file dialogs need Rune's native-file-dialog feature")`；启用后为独立 STA 工作线程，非阻塞 | headless 对话框请求/取消/选择测试；实机 `open-file` / `open-folder` 对话框（`#32770`，标题正确，`WM_CLOSE` 后取消回调触发、进程存活）；截图 `integrations/dialog-open-*.png` |
| 默认程序打开文件（`Tx::open_path`） | **可行** | headless `PathRequest(Open)` 断言；实机探针启动 Notepad 打开 `probe-open-default.txt`（截图 `integrations/open-default.png`，已关闭该窗口） |
| 在资源管理器中定位（`Tx::reveal_path`） | **可行** | headless `PathRequest(Reveal)` 断言；实机探针打开资源管理器 `CabinetWClass` 窗口定位 `drag-drop-fixtures`（截图 `integrations/reveal.png`，已关闭该窗口） |
| 真实拖放来源验证 | **4a 可行**：Rune 有 headless 合成 drop 入口，已写入自动化测试；**4b 可行**：Win32 独立进程来源辅助程序 `drop_source.exe`（`CF_HDROP` + `IDataObject` + `IDropSource` + 真实 `DoDragDrop`）已成功驱动 Rune 窗口完成真实 OLE 拖放；**真实 explorer.exe 手工拖放未由自动化执行**，步骤见 §7 | `run-headless.ps1`、`run-real-drop.ps1`、`drop_source.exe` 输出 |

## 2. 运行方式

```powershell
# github.com 直连不可用时，只在当前 shell 进程设置镜像（不写 git 配置）
$env:GIT_CONFIG_COUNT="1"; $env:GIT_CONFIG_KEY_0="url.https://gh-proxy.com/https://github.com/.insteadOf"; $env:GIT_CONFIG_VALUE_0="https://github.com/"

cd spikes/drag-drop

# 单元测试 + headless 集成测试（首次编译 Rune 约 2 分钟；本次已编译缓存）
cargo test

# 生成临时素材（脚本只写 C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/make-fixtures.ps1

# 构建桌面 demo 与 Win32 拖放来源辅助程序
cargo build --bins

# headless 合成拖放脚本 + PNG 快照 + 可访问性树
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-headless.ps1

# 真实窗口 + Win32 OLE 拖放来源 + 截图 + 前台校验（Mode: auto | rune | win32）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-real-drop.ps1 -Mode auto

# 原生对话框 / 默认程序打开 / 资源管理器定位实机探针
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-real-integrations.ps1
```

临时产物（均不在仓库内）：

- 素材：`C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures\`
  - `still.png`（真实 1x1 PNG）、`panorama.jpg`、`movie.mp4`、`notes.txt`（不支持扩展名）
  - `album\cover.jpg`、`album\UPPER.JPG`、`album\readme.txt`、`album\sub\clip.mp4`、`album\sub\deep\extra.webp`、`album\empty-sub\`
- headless：`C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-spike\headless\`
  - `hover.png`、`rejected.png`、`import.png`、`import-tree.json`、`app.log`、`hover.json`/`drop.json`/`rejected.json`
- 实机拖放：`...\drag-drop-spike\real\`
  - `01-initial-{mode}.png`、`02-hover-{mode}.png`、`03-after-drop-{mode}.png`（全屏 2560x1600）
  - `01-initial-target-{mode}.png`、`02-hover-target-{mode}.png`、`03-after-drop-target-{mode}.png`（窗口裁剪）
  - `app-{mode}.log`、`helper-{mode}.stdout.txt`
- 系统集成：`...\drag-drop-spike\integrations\`
  - `dialog-open-file.png`、`dialog-open-folder.png`、`open-default.png`、`reveal.png`、`probe-*.log`
- 运行汇总日志：`...\drag-drop-spike\cargo-test-final.log`、`clippy3.log`、`run-real-auto-final.out.txt`、`run-real-rune.out.txt`、`run-real-win32.out.txt`、`run-integrations-final.out.txt`

## 3. 能力与 Rune API 对照（源码路径相对 Rune checkout 根）

| 能力 | API / 实现 | Rune 源码依据 |
| --- | --- | --- |
| 接收外部文件拖放 | `El::on_drop_files(|s, files: &[PathBuf], tx| ...)` | `crates/rune-el/src/el/drop.rs:476` |
| 整次拖放接收判定 | `El::accepts_drag(|s, paths: &[PathBuf]| -> bool)`（先于逐文件过滤；返回 false 则整次拖放被拒） | `crates/rune-el/src/el/drop.rs:311-343,569` |
| 悬停高亮 | `El::on_drop_hover(|s, over: bool, tx| ...)`；`Tx::drag_paths()` 在 `true` 时取拖入路径 | `crates/rune-el/src/el/drop.rs:581,704` |
| 拒绝反馈 | `El::on_drop_rejected` / `on_drop_rejected_hover`（注册后 element 会拦截它不接收的拖放） | `crates/rune-el/src/el/drop.rs:609,623,361-363` |
| 下一轮消息循环调度 | `Tx::wake_after_key(WakeKey, Duration)` + `AppSpec::poll`（`Tx::clock()` 取逻辑时钟）；另有 `Tx::wake_after` / `Tx::request_poll` | `crates/rune-el/src/el/tx/wake.rs:109`；`crates/rune-el/src/el/tx.rs:399,430,495,558`；`crates/rune-host/src/app/spec.rs:37-46` |
| 主窗口控制（Rune 优先） | `WindowHandle::{show, set_always_on_top, focus, raise}`；`App::on_ready` 捕获 `WindowHandle`；`with_raw_handle` 取原始 HWND | `crates/rune-host/src/window/handle/requests.rs:30,209-214,230,247`；`crates/rune-host/src/window/handle.rs:686`；`crates/rune-host/src/platform/win32.rs:152` |
| Win32 兜底 | `windows` crate：`SetWindowPos(HWND_TOPMOST/NOTOPMOST)`、`SetForegroundWindow`、`ShowWindow(SW_RESTORE)`、`AttachThreadInput` + `BringWindowToTop` 重试 | `spikes/drag-drop/src/activation.rs` |
| 原生文件/文件夹对话框 | `Tx::open_file` / `Tx::open_files` / `Tx::open_folder` / `Tx::open_folders`（帧结束后请求；Windows 后端在独立 STA 线程跑 `IFileOpenDialog`） | `crates/rune-el/src/file_dialog/tx.rs:14-32,104,137,165`；`crates/rune-shell/src/file_dialog/windows.rs:268-273,405`；feature 定义 `crates/rune/Cargo.toml:166` |
| 默认程序打开 / 资源管理器定位 | `Tx::open_path` / `Tx::reveal_path`（Windows 在后台 STA 线程执行 `ShellExecuteExW` / `ILCreateFromPathW` + `SHOpenFolderAndSelectItems`；headless 只记录请求，用 `Runtime::take_path_requests` 断言） | `crates/rune-el/src/open_path.rs:348,368`；`crates/rune-shell/src/open_path.rs` 文件头说明；`crates/rune-runtime/src/runtime/api/motion.rs:419` |
| Windows OLE 目标实现 | Rune 注册 `IDropTarget`；`Drop` 只把 `FileStep::DropWith` 推入线程本地队列并立刻返回，回调在后续 `flush_files` 帧里分发 | `crates/rune-host/src/platform/win32/drop_target.rs:510-568`；`crates/rune-host/src/window/file_drop.rs:107-160`；`crates/rune-host/src/window/host/events/files.rs:14` |
| headless 合成拖放入口（4a） | `Runtime::drag_files` / `drop_files` / `drag_files_leave` / `drag_files_to`，等价于 headless 脚本的 `drag_files` / `drop_files` 事件 | `crates/rune-runtime/src/runtime/input/drop.rs:214,260,316,323`；`crates/rune-host/src/app/headless_run.rs:278-283` |

## 4. 实现要点

### 4.1 过滤规则（旧版语义 1:1）

`src/drop_rules.rs`：

- 每个拖入路径先 `trim`，空字符串丢弃；
- 以大小写不敏感集合去重，**保留首次出现**；重复判断发生在可导入判断之前（旧版 `seen.Add(path)` 在 `IsImportable` 之前），因此某个被拒绝路径的后续不同大小写重复也会被跳过（有单测覆盖）；
- 接受条件：`Directory.Exists(path)`（存在即接受，内容之后递归扫描）或 `File.Exists(path) && MediaFormats.GetKind(path) is not null`；
- 扩展名表与旧版 `MediaFormats.cs` 完全一致：图片 12 种（jpg/jpeg/jfif/png/gif/bmp/webp/tif/tiff/avif/heic/heif），视频 14 种（mp4/m4v/mkv/avi/mov/wmv/flv/webm/mpg/mpeg/ts/m2ts/3gp/ogv），大小写不敏感；
- 不存在、无权限、IO 错误一律视为不可导入，不抛异常。

差异说明：旧版接收 WPF `string[]`，Rust 的 `PathBuf` 用 `to_string_lossy()` 取字符串（Windows 路径含未配对 UTF-16 代理时会出现替换字符），大小写折叠用 `to_lowercase()` 近似 .NET `OrdinalIgnoreCase`；对正常本地路径等价。

`El::accepts_drag` 使用 `library_ready && !accepted_paths(paths).is_empty()`（对应旧版 `HasLibrary && accepted.Count > 0`），整次拖放任一可导入即接收；`on_drop_files` 内再按同一规则过滤，所以「混合拖放（媒体 + txt + 重复项 + 不存在项）」只把可导入路径送入导入窗口。

### 4.2 投放回调与导入窗口

- `drop-zone` 使用 `on_drop_files` + `accepts_drag` + `on_drop_hover` + `on_drop_rejected` + `on_drop_rejected_hover`；`drop_over` 时在投放区域上挂 `drop-overlay`（`absolute(0,0).w_full().h_full()` 高亮层，显示拖入数量与文件名），拒绝时挂 `drop-rejected-overlay`。
- Drop 回调 `AppState::handle_drop_files` 只做过滤、记录、`tx.wake_after_key(IMPORT_WAKE_KEY, 1ms)`，**不扫描目录、不碰窗口**。
- 导入窗口在 demo 中实现为主窗口内的模态覆盖层（`key = "import-window"`，`role("dialog")`，`El::modal`），不是独立原生窗口；Phase 1 可按旧版改为独立窗口（`App::window` / `App::shared_window`）。
- 文件夹扫描 `scan_import`：文件夹本身作为 depth 0 根节点，子目录先于文件、各自按名称不区分大小写排序；只列支持格式的媒体文件（旧版 `FolderScanner` 行为），保留空目录节点；不跟随符号链接/junction 防止目录环；上限 `MAX_ENTRIES = 2000`、`MAX_DEPTH = 32`，触顶写入提示。
- 导入列表用普通子元素渲染（fixtures 条目少时清楚）；Phase 1 应改用 `El::virtual_rows`/`virtual_items`，并把递归扫描放到 `rune::task::spawn` 后台任务 + `AppHandle::update` 回写，避免大目录阻塞 UI 线程。

### 4.3 时序（关键坑）

旧版 `BrowseView.xaml.cs:281-290` 的注释说明：同步在 Drop 里打开模态导入窗口会让来源窗口（Explorer）仍压在导入窗口上方，因为来源窗口在 `DoDragDrop` 栈内还是前台；所以旧版用 `Dispatcher.BeginInvoke(Background)` 延后到下一轮消息循环，先 `WindowActivation.BringToFront` 再打开导入窗口。

Rune 侧实测/源码要点：

1. Windows 上 OLE `IDropTarget::Drop` 本身**不会**同步调用 `on_drop_files`：Rune 只 `push` 一个 `FileStep::DropWith` 就返回给 OLE（`drop_target.rs:510-568`），来源的 `DoDragDrop` 先结束；回调在随后的 `flush_files` 帧中执行。
2. 但 `AppSpec::poll` 的语义是：任何非 `live_only` handler 运行后，同一帧内还会再跑最多 4 轮 `poll`（`spec.rs:40-45`），且 `Tx::request_poll()` 只是「同帧再跑一轮 poll / 帧外才排到下一轮」。因此若在 Drop 回调后的 `poll` 里立刻提窗，仍可能发生在同一帧/同一轮消息循环，不能直接照搬「poll 里看到 pending 就执行」。
3. 规避：Drop 回调记录 `armed_at = tx.clock()`、`due_at = armed_at + 1ms` 并 `tx.wake_after_key(IMPORT_WAKE_KEY, 1ms)`；`poll_app` 只有 `now >= due_at` 才执行提窗 + 扫描 + 打开导入窗口。同帧 follow-up poll 的 `now == armed_at < due_at` 被跳过；`wake_after_key` 让宿主在 1ms 后调度下一帧，届时 `poll` 才执行。`tests/headless.rs` 的 `drop_callback_returns_immediately_and_next_turn_opens_import_window` 与 `poll_is_the_only_place_that_runs_deferred_work` 断言了「投放帧：pending、未扫描、未开窗；下一帧：只执行一次；后续帧不重复」。
4. 窗口激活顺序沿用旧版 `WindowActivation.BringToFront`：Rune API `show` → `set_always_on_top(true)` → `set_always_on_top(false)` → `focus()` → `raise()`；随后 `with_raw_handle` 取 `HWND`，Win32 兜底：若最小化先 `ShowWindow(SW_RESTORE)`，`SetWindowPos(HWND_TOPMOST)` → `SetWindowPos(HWND_NOTOPMOST)`，`SetForegroundWindow`，若未成为前台则 `AttachThreadInput(当前线程, 前台线程)` + `BringWindowToTop` + 再次 `SetForegroundWindow` 后解除 attach。每次结果写入日志。
5. 注意 `WindowHandle::raise()` 单独只是 `SetWindowPos(HWND_TOP, SWP_NOACTIVATE)`（不激活），不能单独当作"提窗到前台"。

### 4.4 Win32 合成拖放来源（4b）

`src/bin/drop_source.rs` 用 `windows = "=0.101.0"` 实现：

- `#[windows::core::implement(IDataObject)]`：`QueryGetData`/`GetData` 提供 `CF_HDROP`（15），`GetData` 返回 `TYMED_HGLOBAL` 的 `DROPFILES { fWide: TRUE }` + UTF-16 路径列表（双 NUL 结尾），`GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT)` 分配，所有权交给 OLE；
- `#[windows::core::implement(IDropSource)]`：`GiveFeedback` 返回 `DRAGDROP_S_USEDEFAULTCURSORS`；`QueryContinueDrag` 在 `--hover-ms` 内返回 `S_OK` 维持拖放（供截图观察高亮），到时间返回 `DRAGDROP_S_DROP`；
- 创建可见来源窗口并置顶/置前，把目标 Rune 窗口移到屏幕右侧并置顶，`SetCursorPos` 到目标客户区 (72%, 55%)，调用真实 OLE `DoDragDrop(data, source, DROPEFFECT_COPY, &mut effect)`；
- 一个抖动线程每 25 ms 向来源窗口 `PostMessageW(WM_MOUSEMOVE, MK_LBUTTON, ...)` 并微移光标，唤醒 OLE 模态拖放循环（见 §6.3）；
- `DoDragDrop` 返回后等待 `--settle-ms`，读取 `GetForegroundWindow()` 校验是否等于目标窗口，打印 `foreground_is_target=True/False`。

已知限制：这是模拟资源管理器的独立进程 Win32 OLE 来源（真实 `CF_HDROP` + `IDataObject` + `IDropSource` + `DoDragDrop`，由 Rune 窗口的 `IDropTarget` 接收），不是 `explorer.exe` 本身；真实 Explorer 拖放另附人工步骤（§7）。

## 5. 实测结果

### 5.1 自动化测试与静态检查

命令：`cargo test --manifest-path spikes/drag-drop/Cargo.toml --tests --lib --bins -- --test-threads=1`

```
running 5 tests  (drop_rules 4 + import_tree 1)
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
running 7 tests  (tests/headless.rs)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.65s
TEST_EXIT=0
```

7 条 headless 集成测试（`Runtime` / `App::headless_runtime` + 合成 `drag_files` / `drop_files` / `drag_files_leave`）：

1. `hover_highlight_overlay_and_rejected_overlay`：可导入拖入 → `drop_over=true`、`drop-overlay` 挂载且 `drop-zone` 填充色变化；仅不支持路径 → `rejected_over=true`、`drop-rejected-overlay`；离开后清空。
2. `drop_callback_returns_immediately_and_next_turn_opens_import_window`：混合拖入 5 路径（含重复、txt、不存在）→ 投放帧断言 accepted 2 / rejected 3、回调体 `< 100 ms`（实测 300-350 µs）、`pending_drop` 存在、`deferred_runs=0`、`import_open=false`、`import_entries` 为空；下一帧断言 `deferred_runs=1`、导入窗口出现、9 条目录树、嵌套缩进 `      · extra.webp`、相对路径 `album\sub\clip.mp4`；headless 激活报告 `had_window_handle=false` 且备注 headless skipped；点击确认后 `imported_entries=9`。
3. `cancel_closes_import_window_without_importing`：取消后关闭且未导入。
4. `library_unavailable_refuses_drag_without_drop_callback`：切换 `library_ready=false` 后 `accepts_drag` 整次拒绝、出现拒绝覆盖层、`on_drop_files` 未被调用（`drop_trace` 为空）、不产生 pending/导入窗口。
5. `open_file_and_open_folder_dialogs_are_async_and_picked_paths_open_import_window`：`Tx::open_file`/`Tx::open_folder` 产生 `FileDialogKind::Open`/`Folder` 请求；取消回调、文件选择、文件夹选择（递归 8 条结构）依次验证。
6. `open_with_default_program_and_reveal_queue_path_requests`：`take_path_requests()` 精确得到 `[PathRequest{Open}, PathRequest{Reveal}]`；无条目时按钮只更新错误状态且不产生请求。
7. `poll_is_the_only_place_that_runs_deferred_work`：验证 `due_at - armed_at == 1ms` 门控与只执行一次。

静态检查：`cargo fmt --check` 退出 0；`cargo clippy --all-targets -- -D warnings` 退出 0（日志 `clippy3.log`）。

### 5.2 headless 合成拖放快照（4a）

命令：`powershell -NoProfile -ExecutionPolicy Bypass -File spikes/drag-drop/scripts/run-headless.ps1`

- 4 个子命令（hover / rejected / import / tree）全部 `exit=0`。
- `headless\hover.png`：投放区蓝色高亮覆盖层"松开以导入 · 拖入 3 个路径：still.png、album、notes.txt"（完整显示，无叠字）。
- `headless\rejected.png`：红色"不支持的投放内容"拒绝覆盖层。
- `headless\import.png`：主窗口上的导入窗口，标题 `2 个根路径 / 9 项`，列表按层级缩进显示 `still.png`、`album`、`empty-sub`、`sub`、`deep`、`extra.webp`、`clip.mp4`、`cover.jpg`、`UPPER.JPG`，右侧显示相对路径与类型，底部"确认导入/取消"。
- `headless\import-tree.json`：45 帧后的无障碍树（约 93 KB）。
- 日志（`headless\app.log`）关键行：`drop_callback seq=0 result=queued received=4 accepted=2 rejected=2 clock=0.150 due_at=0.151 body_us=215` → `deferred_turn.begin now=0.167` → `deferred_turn.import_window_opened roots=2 entries=9 rejected=2 scan_ms=0.40`。

### 5.3 真实窗口 + OLE 拖放来源（4b）

命令：`powershell -NoProfile -ExecutionPolicy Bypass -File spikes/drag-drop/scripts/run-real-drop.ps1 -Mode auto`（桌面 2560x1600 @150%，屏幕上有其他并行任务窗口；脚本将目标窗口置顶并移至 `(790,40,1740,1170)`，来源窗口在左侧，实际拖入 4 个路径 `still.png, album, notes.txt, still.png`）。

helper 输出（`real\helper-auto.stdout.txt`）：

```
source.target_hwnd=0x16096e
source.target_rect=(790,40)..(2530,1210) drop_point=(2037,697)
source.foreground_before_drag=0x30cea source_hwnd=0x30cea is_source=true
source.query_continue n=1 elapsed_ms=8 -> continue
source.query_continue n=45 elapsed_ms=1120 -> DRAGDROP_S_DROP
source.do_drag_drop.end hr=0x00040100 effect=0x1 queries=45 elapsed_ms=1145
source.foreground_after_drop=0x16096e target_hwnd=0x16096e foreground_is_target=true
```

app 日志（`real\app-auto.log`）：

```
accepts_drag library_ready=true paths=4 -> true
drop_hover over=true drag_paths=Some(4)
accepts_drag library_ready=true paths=4 -> true
drop_hover over=false drag_paths=None
drop_callback seq=0 result=queued received=4 accepted=2 rejected=2 clock=3.564 due_at=3.565 body_us=520 accepted_names=["still.png", "album"]
deferred_turn.begin seq=0 now=3.589 due_at=3.565 armed_at=3.564
deferred_turn.activate seq=0 mode=auto had_handle=true rune=true win32=true hwnd=Some(1444206) minimized=Some(false) fg_before=Some(199914) fg_after=Some(1444206) self_foreground=Some(true) set_fg_ret=Some(true) notes=["rune: show, set_always_on_top(true), set_always_on_top(false), focus, raise", "win32: SetWindowPos TOPMOST=true NOTOPMOST=true"]
deferred_turn.import_window_opened seq=0 roots=2 entries=9 rejected=2 scan_ms=0.29
```

解读：`0x30cea = 199914` 是仍然前台的来源窗口；延迟轮次（Drop 回调 returned 后约 20 ms）执行激活后前台变为 `0x16096e = 1444206`（主窗口，与 `app.on_ready` 的 HWND 一致），`rune` 与 `win32` 均调用，`SetForegroundWindow` 首次返回 true。`DoDragDrop` 返回 `effect=0x1 (DROPEFFECT_COPY)`。

三种激活模式对比（每次均重新运行 `run-real-drop.ps1`）：

| 模式 | app 激活日志 | helper `foreground_is_target` |
| --- | --- | --- |
| `rune`（只用 `WindowHandle::{show,set_always_on_top,focus,raise}`） | `mode=rune-only rune=true win32=false`（不查询 HWND） | `true`（`0x830a62 == 0x830a62`） |
| `win32`（只用 `SetWindowPos`/`SetForegroundWindow` 兜底） | `mode=win32-only rune=false win32=true fg_before=Some(8784998) fg_after=Some(1706838) self_foreground=Some(true)` | `true`（`0x1a0b56 == 0x1a0b56`） |
| `auto`（默认：Rune API 后 Win32 兜底/校验） | `rune=true win32=true fg_before=Some(199914) fg_after=Some(1444206) self_foreground=Some(true)` | `true` |

结论：实测 Rune 自带窗口控制（Topmost 开关 + `focus` + `raise`）已足以把主窗口提到前台；Win32 兜底也已单独验证可用并且能记录/报告真实前台 HWND，建议保留 `auto` 以便未来 Rune 行为变化时兜底并留日志。

截图（均为临时目录）：

- `real\01-initial-target-auto.png`：初始主窗口
- `real\02-hover-target-auto.png`：真实拖放悬停中，投放区蓝色高亮层"松开以导入 / 拖入 4 个路径：still.png、album、notes.txt、still.png"
- `real\03-after-drop-target-auto.png`：Drop 后导入窗口已打开，含 9 条目录树，底栏显示 `mode=auto rune=true win32=true 主窗口已是前台窗口`
- 全屏版本：`real\01-initial-auto.png`、`real\02-hover-auto.png`、`real\03-after-drop-auto.png`（另有 `-rune` / `-win32` 同套截图）

### 5.4 原生对话框、默认程序打开、资源管理器定位

命令：`powershell -NoProfile -ExecutionPolicy Bypass -File spikes/drag-drop/scripts/run-real-integrations.ps1`（通过 `FS_SPIKE_PROBE=open-file|open-folder|open-default|reveal` 触发，避免依赖鼠标点击）。

| 探针 | 实测结果 | 截图 |
| --- | --- | --- |
| `open-file` | 日志 `dialog.open_file.request`；同一进程出现 `#32770` 顶层对话框，标题"选择媒体文件（FrameShelf Spike）"，筛选器"媒体文件 (*.jpg;*.jpeg;*.png;...)"；`WM_CLOSE` 后日志 `dialog.打开文件.cancelled`，`callback_cancelled_logged=True`，`app_alive_after_dialog=True` | `integrations\dialog-open-file.png` |
| `open-folder` | 日志 `dialog.open_folder.request`；同一进程出现 `#32770` 对话框，标题"选择文件夹（FrameShelf Spike）"；`WM_CLOSE` 后日志 `dialog.打开文件夹.cancelled`，`callback_cancelled_logged=True`，`app_alive_after_dialog=True` | `integrations\dialog-open-folder.png` |
| `open-default` | 日志 `path.open_path.queued path=...\probe-open-default.txt`；随后出现新窗口 `class=Notepad title=probe-open-default.txt - Notepad`，用 `WM_CLOSE` 关闭成功 | `integrations\open-default.png` |
| `reveal` | 日志 `path.reveal_path.queued path=...\drag-drop-fixtures\still.png`；随后出现新窗口 `class=CabinetWClass title=drag-drop-fixtures - 文件资源管理器`，`WM_CLOSE` 关闭成功 | `integrations\reveal.png` |

非阻塞说明：Rune Windows 文件对话框在独立 STA 工作线程执行（`rune-shell/src/file_dialog/windows.rs:405` `"rune-file-dialog"`），回调在后续帧触发；实机确认对话框打开期间主程序未退出、关闭（取消）后取消回调正常到达并更新状态。未对对话框打开期间的主窗口重绘逐帧做像素测量；文件/文件夹选择确认路径由 headless 测试覆盖（`resolve_file_dialog(Some(path))`）。

## 6. 已知坑与规避方式

### 6.1 `native-file-dialog` 不在 Rune 默认 features 中（重要）

在本 revision 用一个默认配置的 `rune` 依赖调用 `Tx::open_file` / `Tx::open_folder` 时，实机日志得到：

```
dialog.open_file.request
dialog.打开文件.error file dialogs need Rune's native-file-dialog feature
```

- 原因：`crates/rune/Cargo.toml:10` 的 `default` 列表包含 `desktop-shell`，但**不包含** `native-file-dialog`（定义见 `crates/rune/Cargo.toml:166`）。
- 规避：在依赖上启用 `features = ["native-file-dialog"]`（仍使用规范 git 地址与固定 rev，无需 `[patch.crates-io]`）；启用后本 spike 实机对话框全部通过。
- 对本仓库的影响：根 `Cargo.toml` 的 `rune` 依赖目前同样没有 `native-file-dialog`，Phase 1/4 实现打开文件/文件夹对话框前需要补上该 feature（本 spike 不允许改根 `Cargo.toml`，仅记录）。

### 6.2 Rune `poll` 同帧 follow-up 与「下一轮消息循环」

- `AppSpec::poll` 在任何非 `live_only` handler 后会在**同一帧**再跑最多 4 轮（`crates/rune-host/src/app/spec.rs:40-45`）；`Tx::request_poll()` 是「同帧再 poll 一轮」而不是下一轮消息循环。
- 若在 Drop 回调里只设 `pending=true` 然后在 `poll` 里看到 pending 就提窗，会退化为同帧执行，失去旧版 `DispatcherPriority.Background` 的延迟语义。
- 规避：`due_at = tx.clock() + 1ms` + `tx.wake_after_key(WakeKey, 1ms)`，`poll` 中仅 `now >= due_at` 才执行；headless 测试强制下一帧只执行一次。Phase 1 若改用 `AppHandle::update` 从后台线程回投，同样注意它排到之后的消息循环而非当前帧。

### 6.3 Windows OLE 拖放行为与 `drop_source` 辅助程序

- Rune 的 `IDropTarget::Drop` 只是 `push(FileStep::DropWith)` 后返回（`drop_target.rs:510-568`），`on_drop_files` 在随后的 `flush_files` 帧执行；不要指望在 OLE `Drop` 调用栈里同步跑回调。
- 自动化来源 `drop_source.exe` 踩到的坑：
  1. 没有真实按住鼠标键、且注入的光标移动落在目标窗口上时，`DoDragDrop` 的模态循环既收不到自己线程的消息、也不会调用 `IDropSource::QueryContinueDrag`（实测表现为 CPU 占用升高、helper 卡住且 `on_drop_files` 永不触发）。规避：额外线程每 25 ms 向**来源窗口** `PostMessageW(WM_MOUSEMOVE, MK_LBUTTON, ...)` 并微移光标，OLE 随即正常调用 `QueryGetData`/`GetData`/`QueryContinueDrag`/`DragOver`/`Drop`；整个真实拖放约 1.1s 完成（`queries=45`）。
  2. 测试机为 150% DPI：不调用 `SetProcessDPIAware()` 时 `GetWindowRect`/`SetCursorPos` 与 PowerShell 截图的 `Screen.Bounds` 都是 1707x1067 虚拟坐标而截屏只拿到 2560x1600 的左上角，`SetCursorPos` 落到错误窗口，OLE 返回 `DROPEFFECT_NONE`。规避：helper 与 PowerShell 脚本都先 `SetProcessDPIAware()`，统一用物理像素；窗口按物理像素放大（1740x1170 ≈ 1160x780 逻辑点）以保持逻辑尺寸。
  3. 并行任务共享桌面时其他窗口可能盖住目标窗口/抢前台；自动化中把目标窗口临时置顶并放在屏幕右侧、来源窗口置顶放在左侧（两者不重叠），拖放完成后目标窗口的激活逻辑会把 Topmost 关掉并抢回前台。实测 `fg_before` 为来源窗口、`fg_after` 为主窗口。
  4. `Start-Process -PassThru` 重定向输出时 PowerShell 5.1 的 `Process.ExitCode` 为 `$null`（脚本打印 `helper.exit=` 为空），判断 helper 结果应以 stdout 中的 `effect=0x1` / `foreground_is_target=true` 为准。
- 真实 Explorer 拖放的边界：Windows UIPI 会阻止高完整性级别（管理员）进程向低完整性进程拖放；若手动验证时 Explorer 以管理员运行而 app 不是，会表现为拒绝/无反应。两边保持同一完整性级别即可。

### 6.4 headless 脚本 / 快照工具坑

- Windows PowerShell 5.1 的 `Set-Content -Encoding UTF8` 会写 UTF-8 BOM，Rune 的脚本 JSON 解析器拒绝 BOM（`expected JSON value at line 1, column 1 (byte 0)`）；脚本改用 `[IO.File]::WriteAllText(..., UTF8Encoding($false))`。
- PowerShell 管道 `@(单个事件) | ConvertTo-Json` 会把单元素数组解包成对象而不是 JSON 数组，导致单事件脚本（hover / rejected）不触发；改用 `ConvertTo-Json -InputObject $events`。
- PowerShell 5.1 设置 `$ErrorActionPreference="Stop"` 时，外部命令写到 stderr 的普通信息（Rune 的 GPU/帧统计）会被当成终止错误；`run-headless.ps1` 在调用外部 exe 时临时放宽为 `Continue`。
- headless 运行时没有原生 `WindowHandle`：`activation::bring_to_front` 会记录 `headless/no-window-handle: skipped native activation`，测试明确断言未伪造激活；真实前台行为由 §5.3 桌面脚本验证。
- 高 DPI 下若把窗口物理尺寸设得比逻辑尺寸小（例如物理 980 px = 逻辑 653 pt），固定宽度 760 pt 的导入窗口会被裁切；按逻辑尺寸换算物理像素即可。

### 6.5 其它产品化注意事项

- 导入窗口目前是主窗口内模态覆盖层（`El::modal`）；旧版是独立导入窗口，Phase 1 可改用 `App::window` / `App::shared_window`，同时保留「延迟到下一轮 → 先提窗 → 再开导入窗口」的时序。
- 目录扫描当前在延迟轮次的 UI 线程 `poll` 中完成（小目录 <1 ms）；大目录应移到 `rune::task::spawn` 后台线程 + `AppHandle::update` / `Latest<T>` 回写，并给导入列表用 `El::virtual_rows` 或 `El::virtual_items`（当前普通子元素 + 2000 条上限）。
- `El::on_drop_files` 的目标元素"不接收指针事件"（Rune 文档），高亮层作为其子元素用 `absolute(0,0).w_full().h_full()` 覆盖；悬浮态下隐藏底部文字，避免半透明覆盖层与底层文字叠影。
- `accepts_drag` 是整次拖放判定；`on_drop_rejected`/`on_drop_rejected_hover` 注册后该元素会拦截它不接收的拖放（不再向下透传），要保留旧版"混合拖放只过滤不支持项"就必须在 `on_drop_files` 回调里再过滤。
- `Tx::open_path` / `reveal_path` 仅同步校验语法（空路径、NUL、平台支持），不检查文件存在/权限；Windows 上实际 `ShellExecuteExW` / `SHOpenFolderAndSelectItems` 在后台 STA 线程执行，错误只出现在 Rune stderr 日志，业务层若要给用户反馈应自行先 stat 或使用带结果回调的 API。
- 路径字符串过滤用 `to_string_lossy()` + `to_lowercase()` 近似旧版 .NET 行为；若未来需要严格 `OrdinalIgnoreCase` 或处理未配对代理，可在 `frameshelf-platform-win` 用 `CompareStringOrdinal` 实现。

## 7. 人工验证步骤（含真实 Explorer 拖放）

前置：执行 `scripts/make-fixtures.ps1` 生成素材；`cd spikes/drag-drop && cargo run --bin frameshelf-drag-drop` 启动 demo（标题栏 `FrameShelf Drag-Drop Spike`）。打开一个资源管理器窗口到 `C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures`。

1. **真实拖入高亮**：拖动 `still.png`、`album` 文件夹和 `notes.txt` 一起到右侧"浏览区投放区域"上方不松手。预期：投放区变成蓝色高亮覆盖层，显示"松开以导入 / 拖入 3 个路径：still.png、album、notes.txt"；资源管理器的拖放光标仍可见。
2. **松手时序与导入窗口**：
   - 拖放前先点一下资源管理器使其在前台，并把主窗口放在其右侧/下方；
   - 松开鼠标后，资源管理器结束拖放，主窗口到前台（不被资源管理器压住），随后导入窗口出现在最上层；
   - 列表应为 9 项且保留层级：
     - `still.png`（图片）
     - `album`（文件夹）→ `empty-sub`（文件夹）、`sub`（文件夹）→ `deep`（文件夹）→ `extra.webp`（图片）、`clip.mp4`（视频）、`cover.jpg`（图片）、`UPPER.JPG`（图片）
   - `notes.txt`、`album\readme.txt` 不出现；`body_us` 只有几百微秒，导入窗口不是同步在 Drop 回调里打开的。
   - 点"确认导入"底栏显示"已确认导入: 9 项（2 个根路径）"；再次拖放点"取消"不增加导入数。
3. **过滤/去重/拒绝**：
   - 只拖 `notes.txt` 或不存在的路径：拖入时红色覆盖层"不支持的投放内容"，松手后状态栏"已拒绝投放…"，不打开导入窗口；
   - 拖入含重复路径/大小写变体（例如同一 `still.png` 两次）：导入列表只出现一次；
   - 点击工具栏"资源库: 可用"切换为"不可用"再拖入 `still.png`：整次被 `accepts_drag` 拒绝，出现红色覆盖层且不触发导入窗口；再切回"可用"。
4. **原生对话框（非阻塞）**：点"打开文件"：弹出系统文件对话框（标题"选择媒体文件（FrameShelf Spike）"，默认筛选媒体扩展名）；对话框打开期间主窗口仍在（系统模态于对话框），点取消后底栏出现"打开文件 已取消"；再点一次并选择 `still.png`，导入窗口列出该项。点"打开文件夹"：选择 `album` 文件夹，导入窗口列出其递归树。
5. **默认程序打开 / 资源管理器定位**：确认/取消导入窗口使至少有一条媒体文件（如 `still.png`）在列表中；点"默认程序打开"：系统默认程序打开该文件（本机为 Photos/配置的查看器）；点"资源管理器定位"：资源管理器打开并选中该文件。
6. **最小化/遮挡场景**（可选）：把主窗口最小化或让其他窗口盖住它，再用资源管理器拖入；松开后主窗口应还原/置前并打开导入窗口。`FS_ACTIVATION_MODE=rune|win32|auto` 可分别切换激活策略复测。
7. **手工确认真实 `explorer.exe` 来源**：自动化里 4b 的来源是独立进程的 `drop_source.exe`（真实 OLE `DoDragDrop` + `CF_HDROP`），不是 `explorer.exe` 本体；按步骤 1-3 用真实资源管理器拖放一次，重点确认多文件+文件夹混合拖放、拖放图像/光标与主窗口前台切换与上述自动化结果一致。若失败，先确认资源管理器与 demo 均非"以管理员身份运行"（UIPI 限制）。

## 8. 未验证/限制项

- 真实 `explorer.exe` 拖放未由自动化执行（已提供 §7 手工步骤）；4b 的 `drop_source.exe` 独立进程 OLE 来源已实测成功。
- 多显示器、混合 DPI、100%/200% 缩放下窗口坐标与截图脚本需相应调整（逻辑/物理换算已按 150% 验证）。
- 原生文件对话框在真实用户交互中选择确认（非 `WM_CLOSE` 取消）的完整路径只在 headless 测试中通过 `resolve_file_dialog` 覆盖；实机探针只验证了弹出、筛选器、取消回调与进程存活。
- 导入窗口为内嵌模态层，未验证独立第二窗口（`App::window` / `App::shared_window`）的模态/置顶关系；大目录后台扫描与虚拟化列表留给后续实现。
- 拖放时修饰键（Ctrl/Shift 切换 Copy/Move）与 `El::drop_feedback` 自定义提示文字未纳入本 spike 范围，demo 默认接收 Copy（`DROPEFFECT_COPY`）。
