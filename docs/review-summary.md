# FrameShelf 项目审查总结（P0 / P1 / P2）

> 合并自两份审查报告：
> - 来源会话 1：`ses_d5a02230bffdru8wk1RH4gJLQM`（项目架构与实现隐患）
> - 来源会话 2：当前会话（复核对齐后的审查总结）
>
> 合并日期：2026-12-24
>
> 分级标准：
> - **P0**：数据丢失、安全边界、进程崩溃/不可恢复破坏
> - **P1**：一致性、可用性、性能、逻辑错误
> - **P2**：架构不合理、可维护性、工程流程与加固项
>
> 标注说明：「已核实」表示主会话逐行核对过代码；其余来自并行子审查的代码阅读；「待实测」表示机制成立但具体触发条件需实机确认。

---

## P0 · 数据丢失 / 安全 / 进程崩溃

### P0-1 应用内更新整目录替换安装目录，会永久删除载荷外文件（已核实）

`crates/frameshelf-update/src/apply.rs:203-221`（`swap_directory`）把安装目录改名为 `FrameShelf.old-<ts>`，把暂存目录移入，然后 `apply.rs:330` 无条件 `remove_dir_all(&backup)`。暂存目录只含更新载荷，因此安装目录里**任何不在载荷里的内容被永久删除**：

- 卸载程序消失：`scripts/installer.iss:41-45` 安装 `dist\FrameShelf\*` 并创建指向 `{uninstallexe}` 的卸载快捷方式，而 `scripts/package-release.ps1:92` 的载荷不含 `unins000.*`。
- `sources/`（GPL 源码包）消失：`scripts/build.ps1:292-297` 放入，`package-release.ps1:92` 明确排除。
- 用户数据：库路径来自 `--library` 或最近列表（`crates/frameshelf-app/src/main.rs:500-506`），便携用法下库就在安装目录里，会被一起删掉。`docs/UPDATES.md:101` 声称“资源库和 settings.json 位于安装目录之外，不会被修改”，代码里没有任何校验保证这一点。

**修复**：改为逐文件覆盖 + 白名单保留（`unins000.*`、`sources/`、未知文件迁移而非删除）；替换前显式拒绝/告警“库位于安装目录内”；备份保留一段时间而非立即删除。

### P0-2 更新替换非原子、回滚失败静默忽略，启动清理还会删掉唯一备份（已核实）

- `apply.rs:215-219` 的 `rename(target→backup)` 与 `move_dir_into_place(source→target)` 之间存在“安装目录不存在”窗口；跨卷回退是“复制+删除”，中途失败时 `let _ = fs::rename(&backup, target)`（`apply.rs:217`）返回值被丢弃，错误信息仍写“已回滚”。新版启动失败的回滚分支（`apply.rs:308-312`、`321-325`）三次 `rename` 全是 `let _ =`。
- `cleanup_stale_artifacts`（`apply.rs:355-372`，每次启动由 `main.rs:458` 调用）把残留的 `.old-*` / `.failed-*` 直接删掉——**唯一的旧版本副本在下次启动时被清掉**；当前实现还会无条件清空整个 `updates_root`。
- `apply.rs:286-315`：新进程启动后 3 秒内未退出就当作成功并删除 backup；新版本在 4 秒后崩溃则无法自动回滚。

**修复**：先复制到 `target.new` → 校验 → 单次原子切换；所有回滚检查返回值，失败时保留 `.old-*` 且启动时**不**删除；启动时若发现“安装目录缺失但存在 `.old-*`”自动恢复；健康检查窗口加长或持续观察子进程退出码。

### P0-3 打开资源库/设置失败一律当作“损坏”，丢弃整个数据目录或覆盖备份（已核实）

- `crates/frameshelf-core/src/services/library.rs:205-239` 对除“更新版本创建”外的**任何**错误走 `discard_data_directory`；`library.rs:139-142` 还把清单读取的所有 IO 错误（权限、共享冲突、网络盘瞬时错误）都 `map_err` 成“资源库标识文件已损坏”。
- 触发场景：另一个进程占用 `library.db`（备份工具、杀软、第二个实例）→ 5 秒 busy timeout → `SQLITE_BUSY` → `.frameshelf` 被改名丢弃，评分/标签/进度标记/自定义封面全部消失。
- `library.rs:249-265` 会在第二次失败时**先删掉上一次的 `.frameshelf.discarded`**，改名失败时直接 `remove_dir_all(.frameshelf)`。
- `services/settings.rs:129-142,192-200` 的 `settings.json.bad` 覆盖是同一反模式：读取任意错误就改名覆盖旧 `.bad` 并返回默认值，下次保存后最近库、主题、布局全丢。
- 附带：`library::create` 的 `library.json` 使用非原子 `fs::write`（`library.rs:104-110`），清单半截后下次打开会被判定损坏并触发丢弃流程。

**修复**：只对确认损坏（JSON 解析失败、`SQLITE_CORRUPT`/`SQLITE_NOTADB`）走丢弃路径；`SQLITE_BUSY`/`SQLITE_IOERR`/`SQLITE_LOCKED` 原样返回；备份用带时间戳的唯一名，绝不覆盖或删除已有备份；损坏时提示用户并让其显式确认；清单原子写。

### P0-4 回收站取消语义错乱、工作线程不等待，并可能静默永久删除（已核实 / 待实测）

- **成功删除却返回 `Cancelled`**：`crates/frameshelf-platform-win/src/recycle_bin.rs:186-188` 在检查 `perform_result` / `post_delete_hr` **之前**先判 `cancel.is_cancelled()` 并返回 `Err(Cancelled)`；调用侧 `recycle_bin.rs:91-95` 同样先查令牌再 `recv_timeout`，已经到达的 `Ok(())` 被丢弃。而 `organizer::delete_media_files`（`organizer.rs:668-685`）把 `Cancelled` 当作“没删、保留记录”并直接 return——**文件已进回收站、数据库记录全部保留**，用户看到“已取消”，条目变成一批“丢失”媒体。`delete_folder`（`organizer.rs:603-625`）同理。
- **取消时不 join 工作线程**（`recycle_bin.rs:92-95`）：调用方已上报取消，后台仍可能在继续删除。
- **可能静默永久删除**（待实测）：`recycle_bin.rs:54-57` 使用 `FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI`。当项目无法进入回收站（网络/UNC、可移动磁盘、超过回收站配额、回收站被禁用或已满）时，Shell 会退化为永久删除，而“是否永久删除”的确认被 `FOF_NOCONFIRMATION` 自动确认、错误提示被 `FOF_NOERRORUI` 吞掉，函数仍返回 `Ok(())`。

**修复**：由 sink 的 `post_delete_hr` / `GetAnyOperationsAborted` 判定真实结果，“已成功回收”一律返回 `Ok(())`（可补 `!path.exists()` 后置校验）；取消时等待 worker 的真实结果再映射；删除前校验卷是否支持回收站及配额，不支持或超限时拒绝并返回明确错误，在 trait 层区分“回收”和“永久删除”。

### P0-5 “重启并安装”直接 `process::exit(0)`，会打断进行中的文件操作（已核实）

`crates/frameshelf-ui/src/app_state/update.rs:362-390` 启动助手后无条件退出。移动/移出/重命名/删除文件夹只写状态栏进度、**不置 `library.is_busy`**（`app_state/dialogs.rs:612-687`、`1156-1265`），工具栏 busy 门禁不会禁用“关于”。大批量移动进行中 → 检查更新 → 重启并安装 → 进程立即退出，而文件操作是“先 `fs::rename` 再写库”（`organizer.rs:793-816`），会留下“文件已移动、记录未更新”的库。

**修复**：引入统一的“进行中的文件操作”计数，退出前确认无操作（或先取消并等待收尾）；所有会改文件的操作（移动/重命名/删除/导入）都设置 busy 状态并门禁退出/更新/关闭资源库。

### P0-6 导入在批次落库失败/元数据失败时留下未登记文件（已核实）

- `services/import.rs:169` 与 `192` 的 `Err(other) => return Err(other)`：Move 模式导入 500 个文件，前 100 个已 `fs::rename` 进库，第 100 个触发 `flush` → `add_media` 返回 Sqlite 错误（磁盘满、锁超时、约束冲突）→ 整个导入中止，**当前批次（最多 100 条）被丢弃**，也不清理空源目录。结果是文件已离开原位置、躺在库目录里却没有任何记录，UI 只报“导入失败”。
- `process_plan` 在传输成功后读元数据失败（`import.rs:256-263`）也只记单文件失败，无回滚；Copy 模式同样会留下未登记的副本。
- 写盘路径全部无 fsync：`settings.rs:149-177`、`import.rs:577-619`、`covers.rs:53-61`；断电后 `settings.json` 可能半截（随后触发 P0-3 改名 `.bad`），导入的大文件可能只有部分内容而 DB 记录已在。
- 相关：写库失败后的补偿机制缺失，文件系统与 SQLite 之间没有意图日志/恢复例程；`delete_media_files` 在取消时也会丢弃已收集的 `removable_ids`（`organizer.rs:682-685`），且删除记录时只清理 covers、未清理缩略图缓存（可被 LRU 回收，但会残留）。

**修复**：`flush` 失败时不要中止整个导入（`add_media` 本身幂等），或返回错误前把已传输文件登记/移回；取消/失败路径先把已完成项落库；引入可恢复 journal 或修复例程；关键写入加 `flush`/`sync_all`。

### P0-7 导入“相同文件”判断过弱，会把不同内容误认成同一个文件

- `import.rs:531-545` 的 `is_same_file` 只比较大小 + 修改时间截断到秒。两个不同文件只要大小相同、同一秒内修改就会被判为相同。
- 后果（`build_plans` 441-448 + `process_plan` 250-279）：Copy 模式会跳过复制，把已有的错误文件登记为导入项；Move 模式还会把源文件留在原处、计入 `imported_count`。

**修复**：增加内容哈希或至少文件 ID/完整时间戳校验；无法确认一致时按重名冲突处理而不是跳过传输。

### P0-8 路径边界检查是词法级的：目录联接/符号链接可逃逸资源库，`.frameshelf` 保护也不完整

- `Library::contains_file/contains_folder`、`try_get_relative_path`（`models/library.rs:96-154`）只做词法归一和前缀比较；资源库内一个指向外部的 junction 会被视为库内路径，`move_media`/`rename`/`delete_media_files` 可能在库外操作文件。
- `rename_media` 检查 `contains_file`，删除/移动不检查；`delete_media_files` 直接信任数据库记录的 `location_kind == Library` 后调用回收站；`resolve_path` 对 Library 记录是 `root.join(stored_path)`，绝对路径会**替换掉根**（`models/media_record.rs:45-51`），畸形 `stored_path` 可删/移库外文件。
- `organizer.rs:767-827` 的 `move_one_media` 没有先校验目标路径仍在库内，且 `try_get_relative_path(...).unwrap_or_default()` 失败时会把 `stored_path` 更新为空字符串。
- `is_data_path` 只检查相对路径的第一个组件（`library.rs:146-153`），`.frameshelf` 排除规则在 4 处语义不同（`models/library.rs:146-154` 只看第一段、`organizer.rs:79`、`import.rs:716-720`、`scanner.rs:105-108` 任意层级）：`create_folder(lib, Some("sub"), ".frameshelf")` 能创建、`get_folders` 不列出、`delete_folder` 又允许删除，形成用户选不中却含媒体记录的文件夹；`import.rs:505-529` 的 `normalize_target_folder` 也只过滤空段/`.`/`..`，未排除 `.frameshelf`（UI 目前从文件夹树选目标不可达，但属防御缺失）。
- `validate_folder_name`（`organizer.rs:966-992`）漏了 `CON/NUL/COM1` 等保留名检查（文件名校验有），也没禁止 `.frameshelf`。

**修复**：统一路径规范化与包含性校验（解析真实路径/拒绝 reparse point 逃逸）；所有对 Database 记录执行的文件操作前检查 `contains_file` 且拒绝绝对/含 `..` 的 `stored_path`；统一 `.frameshelf` 排除规则（任意层级、全部入口）；`move_one_media` 失败时不要写空 `stored_path`；补全保留名校验。

### P0-9 图片/动图解码没有源尺寸上限，畸形文件可让进程 abort（已核实机制）

`crates/frameshelf-media/src/image.rs:41-50` 的解码器只有 PNG/GIF/JPEG/BMP/WBMP/ICO（**没有 WebP/AVIF/HEIC/TIFF 解码器**）；`image.rs:101-188`（`decode_image_rgba`）与 `401-519`（`decode_animated_rgba`）都是 `fs::read` 整文件 + 按源尺寸分配缓冲：

- 动图的 256 MiB 预算只约束**输出帧**（`animation_target_size`），合成用的 `canvas`/`work` 各按 `src_w*src_h*4` 分配（`image.rs:442-450`），每帧还有一次 `canvas.clone()` 或 `scale_premul` 的全量拷贝；`all_infos` 一次性收集所有 `FrameInfo`（424-426 行）。
- 静态图路径 `fs::read` 无文件大小上限，对不支持缩放解码的格式（PNG/BMP/ICO）缓冲就是源尺寸；采样因子循环上限写死 4，而缩略图路径允许到 64。
- skia 的 `compute_byte_size` 溢出时返回 `usize::MAX`（按 skia 文档），`vec![0u8; usize::MAX]` 触发分配失败 → **Rust 直接 abort 整个进程**（不可捕获）。
- 预览面板会自动对 `supports_animation` 的文件调用 `load_animation(path, 2048)`（`preview_detail.rs:315`），一个 10000×10000 的 GIF/APNG 就是 400 MB × 2~3 份缓冲；两个入口都没有 `CancelToken`。

**修复**：分配前对源尺寸/文件大小设硬上限（如长边 > 8192 或 > 64 MP 直接返回 `None`）；把工作缓冲纳入预算；`compute_byte_size == usize::MAX` 时返回 `None`；给两个入口加 `CancelToken`。

### P0-10 更新下载没有累计字节上限，可能写满磁盘

`crates/frameshelf-update/src/http.rs:625-697` 的 `download_to_file` 对 WinHTTP 响应流式写盘，没有对已写字节数做 `expected_size` 上限检查；大小校验只在下载完成后的 `lib.rs:396-402` 进行。被劫持/异常镜像持续发送数据可耗尽磁盘（清单签名只保证最终包内容，不限制传输量）。

**修复**：写入前检查 `downloaded + chunk.len() > expected_size` 立即中止；同时限制重定向/响应头体积。

### P0-11 更新助手信任命令行路径参数，可替换/删除任意可写目录

- `frameshelf-update/src/apply.rs:34-90,245-274` + `main.rs:421-427`：`--apply-update` 接受任意的 `--source`/`--target`，没有校验 target 就是当前安装目录、source 位于受控更新目录；本机任意进程都能调用安装目录里的 exe 让它替换/删除任意可写目录。
- `parse_apply_args` 对畸形参数返回 `None`（`source?` 提前返回），导致程序悄悄进入正常 UI 启动流程而不是报错退出。

**修复**：校验 target 为当前可执行文件所在目录、source 位于 `%LOCALAPPDATA%\FrameShelf\updates` 内且完成签名/哈希校验；参数不完整直接报错退出；不要把用户可控的目录路径交给更新助手。

### P0-12 发布 workflow 可从任意分支发布带生产签名的版本，私钥对构建脚本可见（已核实）

- `.github/workflows/release.yml:14` 的 `workflow_dispatch` 没有 `inputs`、没有 `if: github.ref == 'refs/heads/main'`，而 job 拥有 `contents: write` + `UPDATE_SIGNING_KEY` + `GH_TOKEN`。手动触发时分支下拉框可能停在 feature 分支或某个 tag → 用**生产私钥**签名、打 tag、发布为 `/releases/latest`，所有存量客户端会自动安装这个非 main 构建。
- `release.yml:26-28` 把 secret 放在 job 级 `env`，因此 `cargo build --release`（`release.yml:102` → `scripts/build.ps1:124`）执行**所有依赖的 build script** 时都继承签名私钥；`actions/checkout@v4` 默认 `persist-credentials: true` 让工作区内任意进程都能 push。
- 第三方 Action（`checkout@v4`、`dtolnay/rust-toolchain@stable`、`Swatinem/rust-cache@v2`、`actions/cache@v4`）都是浮动 tag，`choco install innosetup` 不固定版本不校验哈希。

**修复**：`workflow_dispatch` 加 main 守卫 + `environment: release` 审批门；`UPDATE_SIGNING_KEY` 移到签名那一个 step；`persist-credentials: false`；Action 固定到 commit SHA；安装工具固定版本并校验哈希。

### P0-13 缩略图单飞没有 RAII 保护，leader panic 会留下永久 `Pending`（已核实结构）

`crates/frameshelf-core/src/services/thumbnails.rs:527-585`：leader 在 `in_flight` 插入条目（534）到清理（564-578）之间，若 `generate_core`（556）panic——注入的生成器是平台代码（Shell COM / libmpv / skia，`shell_thumbnails.rs` 里有 17 处 `expect`）——条目永不移除、状态永远停在 `Pending`。此后该记录的所有请求都走 `wait_for_in_flight`（`thumbnails.rs:902-919`）每 50 ms 轮询到自己的 cancel，**该媒体项的缩略图永久不可用**。

**修复**：用 Drop guard 包裹 leader 分支；`wait_for_in_flight` 加总超时。

---

## P1 · 一致性 / 可用性 / 性能 / 逻辑错误

### 1. 文件系统、导入与扫描

- **文件夹重命名无原子性、无崩溃后对齐**（`organizer.rs:213-250`，`move_directory` → `store.rename_folder`）：断电/崩溃/回滚失败后，整棵子树的 `path`/`folder` 仍是旧名，全部记录变“丢失”；core 里没有重新对齐例程，用户只能“移除丢失项”再重新导入（评分/标签/标记全丢）。
- **扫描器跟随符号链接/目录联接，没有环路检测，也不能取消**：`scanner.rs:81-113` 把 `is_dir() || (is_symlink() && is_dir())` 的目录直接压栈，联接成环会无限枚举/耗尽内存；`scan_folder` 没有 `CancelToken`（`import.rs:95-99` 只在扫描结束后 check）；`import.rs:694-713` 的 `collect_directories_recursive` 同样跟随联接，`remove_empty_source_directories` 可能伸到源目录外的联接目标里删空目录。修复：维护已访问目录真实标识，不进入 reparse point，传递取消令牌。
- **Windows 跨盘剪切导入必然失败**：`import.rs:622-643` 的 `move_file` 直接 `fs::rename`，Windows 跨卷返回 `ERROR_NOT_SAME_DEVICE`，没有 copy+delete 回退。应像 `apply.rs:186-199` 一样做同卷 rename + 跨卷复制删除回退（保留源文件直到复制成功）。
- **导入计划与并发操作的 TOCTOU**：`import.rs` 的 `build_plans` 先检查目标存在、`find_free_target_path` 再找名称，复制时才 `create_new`；Move 的 `move_file` 只做先检查后 `fs::rename`，Windows 上 `fs::rename` 会替换已有目标（`import.rs:632-641` 注释已承认竞态），可能覆盖外部新建文件；`organizer::move_one_media`/`rename_file_core` 同样存在 `exists()` 后 `fs::rename` 覆盖窗口。建议使用无替换语义的 `MoveFileExW` 或打开句柄后校验。
- **`.frameshelf` 目标防御缺失**：见 P0-8 的 `normalize_target_folder` 与排除规则不一致。
- **写盘路径全部无 fsync**：见 P0-6。
- **删除记录时的清理不完整**：`delete_media_files` 只清 covers 不清缩略图（`organizer.rs:695-698`），依赖缩略图 LRU 最终回收。

### 2. 播放 / 媒体 / 缩略图

- **`loadfile` 提前重置状态，上一文件的 `END_FILE` 随后到达**（已核实）：`mpv.rs:514-522` 在发命令前清零状态；UI 先 `stop()` 再 `load()`（`preview_detail.rs:51,59`），旧文件的 `END_FILE(STOP)` 必然在重置之后被消费；`poll_preview_player` 收到任意 `EndFile` 就 `preview.playback_lease = None`（`preview_detail.rs:138-140`，`reason` 字段被忽略）→ **新文件的播放租约被提前释放**，`MediaPlaybackCoordinator` 不再阻止后台缩略图/元数据读取同一文件；若陈旧事件带 error，UI 误报“播放出错”。修复：加 `load_serial`，丢弃旧 serial 的事件。
- **mpv 阻塞调用跑在 UI 线程 / 锁跨越等待**：`screenshot_to_file`（`mpv.rs:555-581`）用同步 `mpv_command`（按 mpv 手册是阻塞的），5 秒 deadline 只覆盖命令返回后的轮询；`with_handle`（`mpv.rs:500-512`）全程持锁，`destroy()` 抢同一把锁；`main.rs:56-65` 的 `AppMpvController::with_player` 又在 `self.player` 外层锁内执行整个 `screenshot_to_file`（包括轮询等待）→ 封面截图卡 UI、关窗卡死、UI 的 `snapshot()/pause` 被阻塞。`destroy()`/`Drop`（`mpv.rs:599-624`）在调用线程同步 join + `terminate_destroy`。
- **`destroy()` 不可线性化**（`mpv.rs:599-603`）：第二次调用看到 `handle == None` 立刻返回，调用方（`main.rs:133-144`）随即销毁子 HWND，而第一个线程还在 `terminate_destroy` → 可能向已销毁窗口呈现。
- **Shell 缩略图单 STA 线程无超时、无消息泵**（已核实无 `GetMessage`/`PeekMessage`/`DispatchMessage`）：`shell_thumbnails.rs:196-214` 的常驻线程串行处理所有请求，`GetImage` 是同步阻塞 COM 调用；调用方 30 秒超时后 worker 仍卡在里面 → 后续所有请求全部 30 秒超时，该库的 Shell 缩略图在进程生命周期内失效。回收站线程（`recycle_bin.rs:112-133`）同样无消息泵、无超时；同一 crate 内两种相反策略（回收站每调用一线程、缩略图单常驻线程）应统一，并考虑看门狗/重建工作线程。
- **格式支持矩阵分裂**（已核实）：`rules/media_formats.rs:7-19` 声明支持 WebP/AVIF/HEIC/TIFF 并把 `.webp`/`.avif` 列为可动图，而 `image.rs:41-50` 的解码器不含这些格式 → 能导入、能出缩略图（走 Shell），预览只显示“无法解码此图片”，没有回退到缩略图（`preview_detail.rs:304-309` 的注释提到回退但代码没实现）。
- **缩略图 LRU 清理与正在读取/刚返回的缩略图存在竞态**：`thumbnails.rs:515-519` 命中后返回路径并异步调度 maintenance；`614-630` 的线程里执行 `touch` + `enforce_limit`，可能把刚返回给 UI、尚未解码的 `<id>.jpg` 删除。UI 解码失败后会在 `ThumbStore::accept` 把该 id 加入永久 `failed`（`ui/src/thumbs.rs:159-176`），当前会话不再重试；`write_thumbnail` 在 `rename` 失败时直接返回已有旧文件（`thumbnails.rs:722-727`），旧缩略图过期且被占用时会继续返回过期图。另 `ThumbnailService` 全局串行生成（`generation_gate`），Shell 单 STA 队列每文件 30 秒超时、libmpv 两次尝试各 30 秒；一个损坏/卡住的文件会阻塞网格所有其他缩略图。
- **EXIF 方向不一致**：缩略图生成 `write_thumbnail` 未应用 EXIF 方向（`image.rs:543-609`），而预览解码 `decode_image_rgba` 应用了方向（`image.rs:109,182`），同一张竖拍照片预览正确、缩略图旋转 90°。
- **解码不可取消 + Rune 任务池无上限**：`rune::task::spawn` 在所有线程忙时新建 OS 线程（`rune-core/src/task/pool.rs:339-371`）；预览解码无 `CancelToken`，快速切换动图会并发多个全尺寸解码；缩略图缓存命中一次就 spawn 一个后台线程（`thumbnails.rs:614-630`）、回收站每次调用新建 STA 线程（`recycle_bin.rs:83-89`）、缩略图 UI 请求每个可见卡片 spawn 一个任务（`app_state/thumbs.rs:59-135`）、预览图片每次切换 selection 都 spawn 解码任务（`app_state/preview_detail.rs:290-330`）。建议统一有界线程池/工作队列，合并同 key 任务，解码类任务传 CancelToken 并按代际取消。
- **基础设施故障与“这个文件没有帧”都压成 `Ok(false)`/`None`**：`mpv.rs:880-889`、`mpv_thumbnail.rs:97-116`、`mediainfo.rs:448-463`；`mpv_observe_property` 返回值全部丢弃（`mpv.rs:433-448`）；请求了 error 级日志却全部扔掉（`mpv.rs:384-391,688`）；`MPV_EVENT_QUEUE_OVERFLOW` 未处理 → 状态可能静默失同步。
- **元数据索引器停止/重启竞争与句柄累积**：`metadata_indexer.rs:242-252` 的 `stop()` 把 `active` 取走取消，但旧线程仍在收尾；此时立刻 `request()` 会看到 `active` 为 `None` 而启动第二个线程，两个线程可同时遍历和写库。`state.handles` 只在 `wait_for_idle` 时清空（319 行），反复切换文件夹会不断 push `JoinHandle` 直到 dispose。
- **查重分组存在 O(n²) 最坏路径**：`rules/duplicate_scan.rs:203-240` 对所有时长在最大容差内的两两组合循环；大量视频时长相同则 10k 视频约 5000 万次比较；`cluster_hashed_indices`（546-578）也是簇数 × 成员数的线性扫描。`pictures_that_could_be_comparable` 应用排序 + 滑动窗口/哈希分桶。

### 3. UI 状态层

- **查重窗口没有虚拟化，缩略图缓存上限 = 候选数**（已核实）：`app_state/duplicates.rs:660-684` 把全部候选交给 `request_thumbs_into` 并 `set_cap(records.len().max(LRU_CAP))`；解码后的 RGBA 全部常驻（480×480×4 ≈ 0.9 MB/张，5000 候选 ≈ 4.6 GB）；`app_state/duplicates.rs:193-224` 的 `checked_size` 对每个勾选项 O(N) 查找，在 `views/duplicates.rs:1456,1544` 每帧调用；`views/duplicates.rs:664-731` 每帧为所有展开行构建元素。几千候选时窗口基本不可交互。
- **过期结果覆盖新状态**（已核实）：`app_state/browse.rs:256-265` 捕获请求时的选择集，`302-305` 在结果里整体写回；查询期间（`get_all_media_tags` + 每条记录一次 `is_file()`，慢盘可达数秒）用户的点击被静默撤销。
- **代数从 0 重新计数**：`app_state/dialogs.rs:209-264`（导入 `candidate_token` 存在对话框状态内）、`app_state/duplicates.rs:34-62,477-489,614-644`（`scan_generation`）。旧实例的结果会写进新实例；查重更严重——旧结果把 `duplicate.cancel` 置空，导致新扫描无法再被取消。
- **UI 线程上的同步等待与 IO**：`start_metadata_indexing` 首行 `stop_metadata_indexing()` → `MetadataIndexer::drop` 的 `wait_for_idle()`（`metadata_indexer.rs:330-335`）在 UI 线程等待不可中断的 `reader.extract`；`confirm_rating_note`（`preview_detail.rs:1341-1361`）同步写库；`dialogs.rs:170`、`browse.rs:949,968`、`preview_detail.rs:548`、`duplicates.rs:996`、`views/toolbar.rs:79` 在 UI 线程做 `is_file()`/`is_dir()`（网络盘可冻结数秒）。这与 `docs/ARCHITECTURE.md:32`“不在 UI 线程执行 SQL 或磁盘 IO”相悖。
- **失败不回滚**：`click_rating_star`（`preview_detail.rs:1190-1223`）先乐观写 `item.record.rating`，失败只 `show_error`；按评分排序时成功后也不重查。
- **刷新时先装全库再按筛选重查**：`app_state/library.rs:251-281` 先把全库记录装进 `browse.items`，再 `reload_browse_async`；网格与“N 项媒体”短暂显示全库内容，与左侧选中文件夹不一致。
- **每次选择变更都触发不可取消的元数据提取**：`preview_detail.rs:398-485`（`CancelToken::new()` 从不取消；空元数据行会被反复重读）→ 按住 ↓ 移动时每秒数十个后台线程各自 MediaInfo 打开文件并排队写库。
- **设置异步保存无序/并发覆盖**：`app_state.rs:1334-1343` 每次克隆快照 spawn 一个任务，`views/mod.rs:150-163`/`dialogs/mod.rs:361-381` 拖动时每个 Move 都落盘 → 旧快照可能最后 `rename` 生效，布局/主题/音量回退；`install_update_now`（`app_state/update.rs:373-379`）又同步 `store.save`，与尚未完成的异步保存并发；Windows 下两个保存同时 `fs::rename` 还可能失败。应串行化保存队列、合并防抖，退出前等待队列落盘。
- **设置/更新原子写的边界问题**：`frameshelf-update/src/verify.rs:89-98` 的 `write_atomic` 使用固定 `path.with_extension("tmp")`，并发写同一路径会互相截断/覆盖；`settings.rs` 的 `fs::rename` 覆盖目标在 Windows 上遇到短暂占用会失败，异步保存又静默忽略错误。
- **O(N×S) 成员判断每帧执行**：`app_state/dialogs.rs:1269-1300`（`tag_picker_assigned_map`）、`543-549`、`629-635`、`1202-1208`、`preview_detail.rs:1198-1201` 用 `Vec::contains` 遍历全部 items；全选 10k 后打开“添加标签”每帧约 10⁸ 次比较。
- **`unreachable!()` 假设对话框变体不变**：`dialogs/mod.rs:459,512,1262,1506,1590`——当前不可达，但任何后台任务在对话框打开时替换 `dialog`，一次按键就会 panic。

### 4. 存储层

- **单工作线程 + 无分页 + 全量加载**：`store/worker.rs` 是无界 FIFO，所有后台任务串行；`LibraryBackend` 没有 limit/offset（`MediaQuery` 无分页字段），`query_media`/`get_all_media_tags` 全量返回；`app_state/library.rs:37-67` 的 `load_snapshot` 每次打开/刷新全量加载并对每条记录 `is_file()`。10k 库在 SSD 上可接受，10 万条或网络盘上是瓶颈。
- **`get_all_media_tags` 的相关子查询是 O(n²) 量级**：`store/tags.rs:230-235` 每一行 `media_tags` 都跑一次 `SELECT COUNT(*) FROM media_tags WHERE tag_id = t.id`；应改成 JOIN 预聚合。
- **panic 被吞成误导性错误**：`store/worker.rs:53` 的 `catch_unwind` 吞掉 job panic，调用方只拿到 `"store worker is closed"`（`worker.rs:102`），GUI 下 stderr 不可见 → SQL 层的 bug 表现为一句无意义错误。
- **`INSERT OR IGNORE` 静默吞掉外键违反**：`store/tags.rs:272` 的 `add_tag_to_media` 对不存在的 `tag_id` 返回 `Ok(())`。
- **不检查影响行数**：`update_file_state`/`move_media`/`rename_media`/`remove_marker`/`update_marker_note` 对不存在的 id 返回 `Ok(())`。
- **大小写折叠不一致**：`store/folders.rs:78` 用 Rust `to_lowercase()`（Unicode），而 `folder_order.folder` 是 `COLLATE NOCASE`（SQLite 仅折叠 ASCII）→ 仅大小写不同的非 ASCII 文件夹名会触发主键冲突，整次保存失败。更大的问题：schema 中 `path/folder/tags.name/tag_groups.name/folder_order.folder` 用 `COLLATE NOCASE`、查询用 `LIKE`（都只 ASCII），而 Rust 侧多处用 `to_lowercase()`（Unicode）；对西里尔、希腊、带重音拉丁等字符，数据库唯一约束、文件夹过滤、导入去重会互相矛盾。建议存一列规范化 key。
- **`SqliteLibraryStore::open` 的路径启发式**：`store/mod.rs:69-70`，名字带点且尚不存在的目录（如 `D:\Photos\2024.05`）会被当成数据库文件创建。当前调用方（`services/library.rs`）都用 `open_library`，未触发，但属潜在陷阱。

---

## P2 · 架构 / 可维护性 / 工程流程

### P2-1 错误分类缺失，错误类型 stringly-typed

- `open_or_recreate`（library）与 `move_to_bad_file`（settings）把瞬时错误当作永久损坏并销毁/覆盖数据，根因是 `Error` 没有“瞬时 vs 永久损坏”的可判定分类；只能靠 `is_newer_version_error` 做子串匹配（`library.rs:241-246` 的 `message.contains("更新版本")`）。建议给 `Error` 增加可判定分类/专用变体。
- core 的 `Error::Invalid(String)`/`Other(String)` 承载面向用户的中文文案，与“便于为局域网协议映射错误码”的目标相反（`error.rs:3-4`）。
- `frameshelf-update` 全链路用 `String`，取消靠 `error == "已取消"` 比较 4 处；增量路径把错误包装后字符串不再相等（`incremental.rs:98-104,350-352`），用户取消会被误判为“增量失败 → 回退完整下载”（`lib.rs:361` 的 `Err(_) => {}` 还丢弃原因）。UI 导入结果用 `message.contains("cancelled")` 同理。
- 平台层把 HRESULT 全部压成 `Error::Other(String)`（`recycle_bin.rs:390-408`），导致 core 里 `Err(Error::NotFound(_))` 与 `Err(Error::Io(e)) if NotFound` 两个分支（`organizer.rs:672-673`）对 Windows 实现是**死代码**——文件在检查与删除之间消失时本应视为可移除，实际记为失败并保留记录。

建议：错误类型化（至少 `Cancelled`、`Corrupt`、`TransientIo`、`NotFound` 等变体）；恢复策略只对“确认损坏”生效，备份永不覆盖；更新/导入/UI 不以字符串作为控制流。

### P2-2 trait 抽象不足与过度并存，核心层边界与实际实现不符

- **抽象不足**：`ThumbnailProvider::thumbnail_path -> Option<PathBuf>`（`traits.rs:244-251`）无法表达“取消/生成失败”，实现只能 `.ok().flatten()`，查重把“缩略图失败”当成“画面未知”从而**隐藏真正的重复**（`duplicate_scan.rs:220-247`）；`ThumbnailFingerprinter::fingerprint -> Option<u64>` 同理；单实例、窗口、`open_path`/`reveal_path` 没有 core trait，其中 `shell_open.rs` 整块是**死代码**（UI 走 `tx.open_path`），“在资源管理器中定位”实际未实现。
- **抽象过度/未接入**：`update_file_state`、`MediaSource`/`MediaLocation` 在 core 里没有生产调用方（`MediaSource` 只在架构测试使用）；`LibraryBackend` 缺批量接口（`move_media`/`save_metadata` 逐条自动提交，10k 文件 = 10k 次 fsync，且期间所有浏览查询排队）。`LibraryBackend` 注释宣称可替换远端后端，但 `import`/`organizer`/`thumbnails`/`metadata_indexer` 直接调用 `std::fs`、依赖 `Library`/`MediaRecord::resolve_path` 和本地路径语义；core 已混入 Windows 专用规则（反斜杠、保留名、`windows_extension`、大小写路径比较）。后续做非 Windows 或远程库时这些抽象需要推倒重来。建议明确“仅 Windows 本地库”或把文件操作抽成 `MediaFileStore`/`MediaSource` 真正注入。

### P2-3 同一规则多处实现且语义不同

路径规范化 5 份（`organizer.rs:1174-1199`、`models/library.rs:157-179`、`import.rs:728-730`、`settings.rs:484-500`、`playback.rs:136-147`）；大小写折叠 4 种（`to_lowercase`、`to_uppercase`、`eq_ignore_ascii_case`、`component_eq`——`to_uppercase` 会把 `ß` 折成 `SS`，影响最近库去重与查重排序）；扩展名提取 2 份逐字重复；时间戳解析/格式化 4 份且规则不一致（`import` 允许 `second == 60`、允许 `+HH` 无冒号；`rules/duplicate_scan` 要求冒号且 `second <= 59`）；空闲文件名 2 份语义不同；查重阈值常量 3 份、相似度公式 2 份；`metadata_indexer::run_walk` 与 `duplicate_scan::measure_missing_durations` 是同一段游标遍历的两份实现。建议抽出 `rules/path.rs`、`rules/timestamp.rs`，查重阈值只留一处，统一 `.frameshelf` 排除与大小写折叠规则。

### P2-4 迁移机制缺失

`schema_version` 永远为 1（`store/schema.rs:75`），迁移只有“幂等建表 + 一个手写的 `ensure_tag_group_column`”，没有版本化迁移步骤；`ensure_schema_version` 对 `< 1` 和 `> 1` 都直接拒绝。任何未来的列/索引变更都要再加一个 `ensure_*`，且没有测试保证顺序。`docs/DATA_COMPATIBILITY.md:227` 也承认“当前没有按版本执行的迁移脚本”。

### P2-5 `AppState` 上帝对象 + 后台回写各写一套

`app_state.rs:1061-1092` 28 个字段、`app_state/*` 9 个文件 343 个 `pub fn`，`PreviewState` 另有 36 个字段；职责覆盖资源库会话、文件夹树、标签、浏览、播放状态机、详情、导入/移动/重命名/删除、查重窗口、更新、主题与设置、窗口几何、后台任务。每个后台操作自己实现“代数 + 回写 + 取消”（`library.generation`、`browse.generation`、`metadata_generation`、`scan_generation`、`duplicate_thumb_generation`、`load_token`…），有的从 0 重新计数。建议按领域拆成 `BrowseModel`/`PreviewController`/`DuplicateSession`/`ImportSession`/`UpdateSession`，把“后台任务 + 回写”抽象成带全局代数与取消的 `Op<T>`，一次性解决 P1 里的过期覆盖问题。

**最值得拆分的巨型函数**：`views/duplicates.rs:968-1447` `build_preview_pane`（约 480 行，与 `views/right.rs:360-597` 的播放控件几乎同构且行为已出现差异）、`views/duplicates.rs:296-750` `build_left_results`（约 455）、`views/right.rs:775-1216` `build_detail`（约 442）、`dialogs/mod.rs:563-1000` `build_import`（约 438）、`app_state/dialogs.rs:774-1073` `confirm_text_prompt`（约 300，8 个 purpose 各写一遍 spawn+回写+失败重开）、`app_state/duplicates.rs:477-646` `start_duplicate_scan`（约 170，含在共享池线程上阻塞 `join()`）。另有整段重复：`dialogs/mod.rs:44-131` 与 `151-247` 的消息弹窗构建几乎逐行相同。

### P2-6 可观测性缺口

GUI 子系统（`main.rs:10`）下没有 panic hook、没有日志文件，`eprintln!`/`println!` 在无控制台时是空操作；错误普遍降级为 `Ok(false)`/`None` 且不留痕迹。用户的“视频缩略图全没了”“检查不到更新”这类问题目前无法诊断（更新助手的失败只写 `apply.log`，UI 不回显）。建议：安装 panic hook 写日志文件、统一错误日志/诊断级别，并把后台失败暴露到可查看日志。

### P2-7 工程流程与发布校验

- **没有测试/clippy/fmt 的 CI**：`.github/workflows/` 只有 `release.yml`，从不运行 `cargo test`，也从不调用 `smoke-package.ps1`、`verify-clean-package.ps1`、`verify-update-path.ps1`、`test-update-e2e.ps1`。仓库有大量高质量测试（store/services/legacy 兼容/headless UI），但只在本机跑。
- **签名密钥与客户端公钥的一致性无自动校验**：签名后只检查 `.sig` 存在（`package-release.ps1:154-167`），不调用 signer 的 verify，也不比对 `frameshelf-update/src/lib.rs:28-29` 的内置公钥。Secret 放错密钥 → CI 全绿、Release 正常，但所有客户端拒绝更新。
- **发布资产校验偏弱**：`release.yml:134-135` 只检查“非空”；`package-release.ps1:181-183,209-211,221-226` 关键资产缺失只告警；`release.yml:127-133` tag 已存在时直接复用旧 tag 挂新产物；checkout 未固定 `ref: github.sha`，构建的可能是比触发提交更新的 HEAD。
- **版本号三处来源**：`build.ps1:367` 用 exe 版本资源、`package-release.ps1:64` 与 `release.yml:40` 各抄一份正则；`build.rs:99-102` 找不到 `rc.exe` 时只 warning 继续；`Cargo.toml:14` 的注释说“两段式版本”，与三段式实现矛盾。
- `Cargo.toml:31` 的 `unused_dependencies = "allow"` 与“脚手架阶段”注释应已过时；没有配置 clippy lint；没有 `rust-toolchain.toml`（CI 用 `stable`，编译器随时间漂移）。
- 建议：新增 `cargo test --locked` + clippy + fmt 的 PR/push CI；签名后用内置公钥验签；资源齐全校验；固定依赖/工具链版本；`workflow_dispatch` 与签名密钥隔离（见 P0-12）。

### P2-8 文档漂移

`README.md:22` 声称 `tests/ui` 放 Rune headless 测试（实际只有 `.gitkeep`）；`docs/ARCHITECTURE.md:8-13` 的 workspace 结构漏了 `frameshelf-update` 与 `frameshelf-release-signer`；`docs/UPDATES.md:101` 关于“资源库不会被修改”的声明与实现不符（见 P0-1）；`docs/ARCHITECTURE.md:32` 关于“不在 UI 线程执行 SQL 或磁盘 IO”与现状不符（见 P1-UI）。

---

## 值得肯定

- 依赖方向严格且有测试守护（`architecture_boundaries.rs` 扫描源码与 manifest）。
- 存储层：全参数化、排序字段白名单、LIKE 转义、分块绑定、`RETURNING`、事务边界清晰、外键与 WAL 按连接设置。
- 生产代码几乎零 `unwrap`/`expect`（1282 处 `unwrap` 绝大多数在 `#[cfg(test)]` 里）。
- 取消令牌、播放租约（RAII + 引用计数）、缩略图 token + LRU、浏览网格虚拟化、`ThumbStore` 的 pending/failed/stale 状态机都写得干净。
- 更新系统：整清单 Ed25519 验签无旁路、Zip Slip 防护（`enclosed_name`）、符号链接拒绝、强制单一顶层目录、未登记/缺失文件双向校验；没有关闭 TLS 校验的调用。
- 第三方二进制哈希锚定（libmpv 归档与包内逐文件 SHA-256，失败即中止）。
- 纯规则层（`window_size`、`column_ratios`、`media_formats`、`batch_rename` 等）对 NaN/Infinity/UTF-8 边界处理得当且测试充分。

---

## 建议的修复顺序

1. **更新与发布安全**（P0-1、P0-2、P0-10、P0-11、P0-12）：逐文件覆盖 + 白名单保留载荷外内容 + 原子可验证回滚；下载大小上限；校验 apply 参数；workflow 触发守卫与凭据隔离；签名后用内置公钥验签。
2. **数据恢复与回收站语义**（P0-3、P0-4、P0-5）：区分瞬时错误与确认损坏、备份不覆盖；回收站按 worker 真实结果返回、取消后 join、区分回收/永久删除、HRESULT 映射为类型化错误；引入进行中文件操作计数并门禁退出。
3. **导入一致性与路径边界**（P0-6、P0-7、P0-8 + P1 文件操作）：修复 `is_same_file` 误判、跨盘剪切、扫描符号链接环路；文件与 DB 双写补偿/意图日志；真实路径包含性校验与统一 `.frameshelf` 排除。
4. **解码内存与媒体播放安全**（P0-9 + P1 播放/媒体）：源尺寸/内存硬上限 + 可取消；`load_serial` 丢弃陈旧 END_FILE；mpv 阻塞调用与 `destroy()` 移出 UI 线程/锁不跨等待；Shell 缩略图工作线程看门狗。
5. **缩略图与 UI 状态机**（P0-13 + P1 UI/性能）：单飞 RAII 保护；统一任务池与设置保存队列；查重窗口虚拟化与固定缓存上限；统一 `Op<T>`（代数 + 取消），移除 UI 线程同步等待。
6. **架构与工程流程**（P2）：规则去重、错误类型化、版本化迁移、拆分 `AppState`/巨型函数、补日志与 panic hook、建立测试/校验 CI 与发布资产完整性检查。

---

> 注：如需直接修复，建议按上述第 1~3 项开始（都是“会毁数据”的路径，改动范围可控：`apply.rs`、`http.rs`、`library.rs`、`settings.rs`、`recycle_bin.rs`、`import.rs`、`organizer.rs`）。
