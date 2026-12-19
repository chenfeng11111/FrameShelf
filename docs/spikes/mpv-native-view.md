# Spike 2：libmpv 嵌入 Rune `El::native_view`（Windows 子 HWND）

> 日期：2026-12-19
> Spike 代码：`spikes/mpv-native-view/`（独立 Cargo workspace，不加入根 workspace；本文所有路径相对仓库根，Rune 源码路径相对本地 checkout `C:\Users\chenf\AppData\Local\Temp\opencode\rune`，mpv 头文件路径在临时目录 `C:\Users\chenf\AppData\Local\Temp\opencode\mpv-src\client.h`）
> Rune revision：`60cc4d6173295bc40ed772d48fe60587ee4b1669`
> 本机环境：Windows 11 家庭中文版（NT 10.0.26200.0）、rustc/cargo 1.100.1、NVIDIA GeForce RTX 3060 Laptop GPU + Intel Iris Xe、显示器 `\\.\DISPLAY1` 2560×1600 @ 150%（DPI 144、Rune scale 1.5）、系统盘 NVMe SSD（SanDisk Ultra 3D NVMe SSD）。

---

## 1. 结论

**方案可行。** libmpv 可以稳定嵌入 Rune `El::native_view` 承载的应用自建子 HWND：

- Rune 负责分配视频矩形并维护一层容器 HWND；应用通过 `NativeView::window_handle()` 取得该容器 HWND，在其内创建自己的子窗口（窗口类 `FrameShelfMpvHost`），把子 HWND 作为 `wid` 传给 mpv。Rune 会把该直接子窗口自动调整到容器大小，窗口移动/缩放时视频区域跟随。
- 同一 Rune 窗口内两个独立播放器实例（两个 `NativeView` 槽 + 两个应用子 HWND + 两个 `mpv_handle`）可同时渲染；对其中一个调用 `mpv_terminate_destroy` + 销毁子 HWND/卸载 `native_view`，另一个继续播放且渲染不受影响。
- 播放/暂停/停止/精确 seek/倍速/音量/静音、懒创建（选中媒体不建 mpv、点播放才 `loadfile`）、`stop` 卸载文件并释放文件句柄、`switch` 释放前一文件、`destroy`/退出释放句柄均已实测通过（81 项 PASS / 0 FAIL）。
- 实测 `vo=gpu-next` + `gpu-api=d3d11` + `hwdec=auto-safe` 生效；`hwdec-current=d3d11va`，日志 `VO: [gpu-next] 640x360 d3d11[nv12]`，D3D11 feature level 12_1，桌面截图确认视频帧显示在子 HWND 内（`shots/01-playing-clip.mp4.png` 等）。
- Rune 画布内 anchored 下拉框覆盖在播放中的视频顶部时保持完整显示（Rune 通过 occluder + `SetWindowRgn` 裁剪宿主窗口，`shots/04-rune-dropdown-over-video.png`）；`Tx::popup_menu` 的 Win32 原生菜单同样覆盖在视频之上（`shots/05-native-popup-menu-over-video.png`）。**控制条必须放在视频矩形之外**；跨越视频区域的 Rune UI 应使用 Rune 的 anchored/overlay 机制（参与 occluder 计算），否则会被子 HWND 盖住（airspace）。
- 尚未验证/需人工验证：倍速保音调的听感、运行时跨 DPI 显示器拖动、真实鼠标点击视频区域后的焦点/快捷键路由、真实第二 OS 窗口、机械硬盘/网络盘上的缓存基线、圆角/滚动/模态等边界视觉。详见 §8。

---

## 2. 运行方式与代码结构

```powershell
# 1) 首次编译 Rune（github.com 直连不可用时，仅在当前进程设置镜像）
$env:GIT_CONFIG_COUNT = "1"
$env:GIT_CONFIG_KEY_0 = "url.https://gh-proxy.com/https://github.com/.insteadOf"
$env:GIT_CONFIG_VALUE_0 = "https://github.com/"

cd D:\project\FrameShelf\spikes\mpv-native-view
cargo build

# 2) 一键端到端验证（会生成测试视频、截图、报告与日志到临时目录）
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1

# 3) 交互 demo
.\target\debug\mpv-native-view.exe `
  --dll C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll `
  --media C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\media\clip.mp4 `
  --media C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\media\clip2.mkv `
  --media C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\media\clip3.webm
```

- 独立 workspace：`spikes/mpv-native-view/Cargo.toml` 含 `[package]`、空 `[workspace]`、`edition = "2024"`，依赖 `rune = { git = "https://github.com/anomalyco/rune", rev = "60cc4d6173295bc40ed772d48fe60587ee4b1669" }`、`libloading = "=0.9.1"`、`raw-window-handle = "=0.6.2"`、`windows-sys = "0.61"`（只用于 Win32 子窗口/查询）。
- 根 `Cargo.toml` / `.rune-pin.json` 未改动；`spikes/mpv-native-view/Cargo.lock` 与 `target/` 由根 `.gitignore` 忽略。
- 代码：
  - `src/main.rs`：Rune 视图（两个播放器面板、控制条、Rune 下拉框覆盖层）、状态机、`--cmd-file` 命令驱动与 `--report` JSONL 输出。
  - `src/mpv.rs`：`libloading` 动态加载 `libmpv-2.dll`、手写最小 FFI（逐条对照 `client.h`）、选项基线、属性/命令、事件与日志排空、`mpv_terminate_destroy`。
  - `src/win.rs`：在 Rune `NativeView` 容器 HWND 内创建/随容器尺寸调整/销毁应用子 HWND，Win32 诊断查询。
  - `scripts/verify.ps1`：PowerShell + `System.Drawing` 桌面截图与像素统计、独占打开/重命名句柄测试、mpv 属性读取断言。
  - `README.md`：运行说明。

### 2.1 DLL 获取顺序与来源

1. 先检查 `target/libmpv/libmpv-2.dll`：Spike 执行时该目录**尚不存在**（另一 agent 的自建流水线未产出产物）。
2. 因此从 `gh-proxy.com` 镜像下载预编译包到临时目录（当时仅用于 spike，不进入仓库、不作为发布物；**后续项目已改为固定使用同一份预编译包，见 `third_party/README.md`**）：
   - 来源：`shinchiro/mpv-winbuild-cmake` release `20261210` 的 `mpv-dev-x86_64-20261210-git-afd386480c.7z`（URL：`https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z`，经 `https://gh-proxy.com/` 访问）
   - 落盘：`C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll`（123,267,584 字节，SHA-256 `0CDEA144D82472C0FA7B74E6184D30CBEA123D2BCAD9F4F8DEC9BDED4FCCB62A`）
   - 自报版本：`mpv v0.42.0-269-gafd386480`，FFmpeg `N-129782-ga08586ab6`，client API version `131079`（2.7）。
3. 应用通过 `--dll <path>` 或环境变量 `FRAMESHELF_LIBMPV_DLL` / `FRAMESHELF_LIBMPV` 接收 DLL 路径（都未提供时默认 `target/libmpv/libmpv-2.dll`）。`verify.ps1` 按「`target/libmpv/` 优先，否则临时预编译 DLL」的顺序选择。
4. 加载方式：`libloading::os::windows::Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH)`，使 DLL 同目录的依赖可被搜索。

---

## 3. 使用的 Rune / mpv API（附源码依据）

### 3.1 Rune（本地 checkout，路径相对 Rune 仓库根）

| API | 用途与签名要点 | 源码依据 |
| --- | --- | --- |
| `El::native_view` | `pub fn native_view(self, view: &(impl AsHostedNativeView + ?Sized)) -> Self`；在元素布局框内承载应用自有平台视图；容器按元素位置/裁剪/圆角/透明度/绘制顺序同步，unmount 仅隐藏，最后一个克隆 drop 时销毁/释放 | `crates/rune-el/src/el/rare/native_view.rs:106-140`；生命周期说明 `crates/rune-shell/src/native_view/mod.rs:1-21` |
| `NativeView::new` / `in_window` / `id` | `NativeView` 为 `Clone` 槽；Windows 在创建时即建立 clip + container 双层 HWND（未挂载时停在隐藏的 `HWND_MESSAGE` parking 窗口下）；`in_window()` 表示是否已挂到活动窗口 | `crates/rune-shell/src/native_view/mod.rs:198-222, 261-367`；`crates/rune-shell/src/native_view/windows/backend.rs:157`（`new`） |
| `NativeView: HasWindowHandle` | `window_handle()` 返回容器 `HWND`（`RawWindowHandle::Win32(h).hwnd`）；仅在同线程且窗口存活时可用，容器 HWND 在 unmount/remount/换父窗口后保持不变 | `crates/rune-shell/src/native_view/mod.rs:464-471`；`crates/rune-shell/src/native_view/windows/backend.rs:351`（`window_handle`，返回 `container_hwnd`） |
| Windows 子窗口自动调整 | `NativeView` 容器是 Rune 拥有的双层窗口；容器 `WM_SIZE` 时 `resize_direct_children` 把所有直接子 HWND 同步调整到容器客户区大小；`has_subviews()` 用 `GetWindow(container, GW_CHILD)` 检测应用子窗口 | `crates/rune-shell/src/native_view/windows/wndproc.rs:284`（`resize_direct_children`）、`:313`；`backend.rs:338`（`has_subviews`） |
| occluder / `SetWindowRgn` | 非模态 overlay / anchored popover 等被记录为 `NativeViewDraw::occluders`，Windows 后端用 `SetWindowRgn` 从宿主 `clip_hwnd`/`container_hwnd` 扣掉被遮挡区域，避免 Rune 浮层被 native_view 盖住 | `crates/rune-el/src/el/rare/native_view.rs:142-179`（`native_view_under` 文档亦描述）；`crates/rune-shell/src/native_view/windows/backend.rs:462, 516-533, 545-626` |
| `El::anchored` | `pub fn anchored(self, key, side, align, gap) -> Self`；把浮层锚定到 keyed 元素，根节点挂载可避开裁剪祖先；用于本 spike 的窗口内下拉框（`Side::Bottom, Align::Start`），覆盖视频顶部 | `crates/rune-el/src/el/anchor.rs:107` |
| `Tx::popup_menu` | `pub fn popup_menu<S: 'static>(&mut self, menu: PopupMenu, anchor: impl Into<PopupAnchor>, on_pick: impl FnOnce(&mut S, Option<&str>, &mut Tx) + 'static)`；帧结束后弹原生菜单；本 spike 用 `PopupMenu::picker` 做覆盖视频的 Win32 弹出菜单 | `crates/rune-el/src/popup_menu/mod.rs:98`；`crates/rune-el/src/popup_menu/menu.rs:169`（`picker`） |
| `AppSpec::poll` / `Tx::wake_after` | `poll: Option<fn(&mut S, f64, &mut Tx) -> bool>` 每帧开始调用；`tx.wake_after(Duration)` 调度下一次 poll（不阻塞 UI 线程）；本 spike 在 poll 中排空 mpv 事件/日志、处理命令文件并每 80ms 自唤醒 | `crates/rune-host/src/app/spec.rs:46-48`；`crates/rune-el/src/el/tx.rs:399` |
| `App::new(spec).with_state(state).run()` | 以预构造状态（含 CLI 配置与已加载 DLL）启动应用；`AppSpec::new` 需提供占位 `init`（panic 不会被调用） | `crates/rune-host/src/app.rs:333`；`crates/rune-host/src/app/spec.rs:85-98` |
| `Tx::quit` | `pub fn quit(&mut self)`；本 spike 在 `quit` 命令中先显式释放播放器再退出 | `crates/rune-el/src/el/tx/quit.rs:22` |
| `Runtime::native_views`（参考） | headless 下报告布局位置 `NativeViewDraw`（本 spike 不做 headless 断言，仅实机窗口验证） | `crates/rune-runtime/src/runtime/api/scaled_paint.rs:101` |

### 3.2 libmpv C API（对照 mpv v0.42.0 `include/mpv/client.h`）

本地核对用的头文件：`C:\Users\chenf\AppData\Local\Temp\opencode\mpv-src\client.h`（经 `gh-proxy.com` 从 `raw.githubusercontent.com/mpv-player/mpv/v0.42.0/include/mpv/client.h` 下载，86,136 字节）。`src/mpv.rs` 只声明了实际使用的入口：

| 声明（`client.h` 行号） | 说明 |
| --- | --- |
| `unsigned long mpv_client_api_version(void)`（:266） | 启动打印并写入 `report.jsonl`（实测 `131079` → 2.7） |
| `const char *mpv_error_string(int error)`（:390） | 错误码转可读字符串 |
| `void mpv_free(void *data)`（:399） | 释放 `mpv_get_property_string` 返回的字符串 |
| `mpv_handle *mpv_create(void)`（:481） | 创建句柄（libmpv 默认隔离用户配置、idle 模式） |
| `int mpv_initialize(mpv_handle *ctx)`（:503） | 设置完 `wid` 与全部选项后初始化 |
| `void mpv_destroy(mpv_handle *ctx)`（:515） | 初始化失败（如选项错误）时清理未初始化句柄 |
| `void mpv_terminate_destroy(mpv_handle *ctx)`（:542） | 销毁播放器并阻塞等待核心完全销毁（停止线程/释放资源/文件） |
| `int mpv_set_option_string(mpv_handle *ctx, const char *name, const char *data)`（:892） | 初始化前设置基线选项与 `wid` |
| `int mpv_command(mpv_handle *ctx, const char **args)`（:908） | NULL 结尾参数数组：`loadfile <path> replace`、`stop`、`seek <秒> absolute+exact` |
| `int mpv_set_property(mpv_handle *ctx, const char *name, mpv_format format, void *data)`（:1078） | 设置 `pause`/`mute`（`MPV_FORMAT_FLAG=3`，:699）、`volume`/`speed`（`MPV_FORMAT_DOUBLE=5`，:707） |
| `int mpv_get_property(mpv_handle *ctx, const char *name, mpv_format format, void *data)`（:1134） | 读取数值/标志属性做断言 |
| `char *mpv_get_property_string(mpv_handle *ctx, const char *name)`（:1150） | 读取 `path`、`options/*`、`video-format`、`hwdec-current`、`mpv-version`、`ffmpeg-version` 等；用 `mpv_free` 释放 |
| `int mpv_request_log_messages(mpv_handle *ctx, const char *min_level)`（:1687） | 创建后、初始化前设为 `"v"`，通过事件队列捕获日志 |
| `mpv_event *mpv_wait_event(mpv_handle *ctx, double timeout)`（:1720） | 非阻塞（timeout `0.0`）排空事件；返回指针仅到下一次调用有效 |
| `enum mpv_format`（:630） | `MPV_FORMAT_FLAG=3`、`MPV_FORMAT_DOUBLE=5` |
| `enum mpv_event_id`（:1246） | `NONE=0`（:1250）、`SHUTDOWN=1`（:1257）、`LOG_MESSAGE=2`（:1261）、`START_FILE=6`（:1281）、`END_FILE=7`（:1286）、`FILE_LOADED=8`（:1291）、`SEEK=20`（:1345）、`PLAYBACK_RESTART=21`（:1352）、`QUEUE_OVERFLOW=24`（:1367） |
| `struct mpv_event`（:1585-1606） | `#[repr(C)] { event_id: c_int, error: c_int, reply_userdata: u64, data: *mut c_void }`（C enum 按 4 字节 int；x64 布局 24 字节） |
| `struct mpv_event_log_message`（:1438-1462） | `#[repr(C)] { prefix: *const c_char, level: *const c_char, text: *const c_char, log_level: c_int }` |
| `struct mpv_event_end_file`（:1508） | 仅读取首个 `int reason` 字段写入日志（`reason=2` 对应 `MPV_END_FILE_REASON_EOF`，最终运行日志可见 `end-file error=0 reason=2`） |

说明：`mpv_command` 与 `mpv_set_property` 等函数在头文件里使用 C 链接约定（x64 与 `extern "system"` 相同，spike 用 `extern "C"`）。`MpvApi` 由 `Rc` 持有，所有 `Mpv` 实例共享同一份已解析函数指针，库在进程生命周期内不卸载。

---

## 4. mpv 配置基线

`src/mpv.rs::OPTION_BASELINE` 在 `mpv_initialize` 前用 `mpv_set_option_string` 逐项设置；初始化后用 `mpv_get_property_string("options/<name>")` 回读（最终运行 `dump-options 0` 输出）：

```json
{"vo":"gpu-next","gpu-api":"d3d11","hwdec":"auto-safe","osc":"no","osd-level":"0",
 "input-default-bindings":"no","input-vo-keyboard":"no","input-cursor":"no",
 "audio-pitch-correction":"yes","volume-max":"100.000000","cache":"yes",
 "demuxer-readahead-secs":"3.000000","demuxer-max-bytes":"67108864",
 "cache-secs":"3.000000","wid":"9374796"}
```

| 选项 | 取值 | 回读/说明 |
| --- | --- | --- |
| `vo` | `gpu-next` | 回读 `gpu-next`；日志 `VO: [gpu-next] 640x360 d3d11[nv12]`、`vo/gpu-next/d3d11: Using Direct3D 11 feature level 12_1` |
| `gpu-api` | `d3d11` | 回读 `d3d11` |
| `hwdec` | `auto-safe` | 回读 `auto-safe`；本机 `hwdec-current=d3d11va`，解码器 `h264-d3d11va`（NV12 上传） |
| `wid` | 应用子 HWND（十进制字符串） | 回读 `9374796` = `0x8f0c4c`（与 status 报告的应用子 HWND 一致）；日志 `option wid=... (0x8f0c4c)` |
| `osc` | `no` | 回读 `no`（关闭 mpv 自带 OSC） |
| `osd-level` | `0` | 回读 `0` |
| `input-default-bindings` | `no` | 回读 `no` |
| `input-vo-keyboard` | `no` | 回读 `no` |
| `input-cursor` | `no` | 回读 `no` |
| `config` | `no` | 显式禁用用户配置（libmpv profile 默认即隔离） |
| `terminal` / `input-terminal` | `no` | 不向终端输出、不接管终端输入 |
| `audio-pitch-correction` | `yes` | 回读 `yes`；日志出现 `[v] autoaspeed: adding scaletempo2`、`removing audio speed filter`、再次 `adding scaletempo2` |
| `volume-max` | `100` | 回读 `100.000000`；默认音量由代码在初始化为后设为 `80`（对齐旧版预览默认值） |
| `cache` | `yes` | 回读 `yes`（慢盘缓存基线） |
| `demuxer-readahead-secs` | `3` | 回读 `3.000000`（慢盘缓存基线） |
| `demuxer-max-bytes` | `64MiB` | 回读 `67108864`（= 64 MiB；慢盘缓存基线） |
| `cache-secs` | `3` | 回读 `3.000000`（慢盘缓存基线） |
| `keep-open` | `no` | 播放到 EOF 时卸载文件并回到 idle（与 `stop` 表现一致：`idle-active=true`、`path` 不可读） |
| `idle` | `yes` | libmpv 默认即 idle，显式写出 |

### 4.1 慢盘参数基线（约 3 秒预读语义）

按 mpv v0.42.0 `DOCS/man/options.rst`（下载到 `C:\Users\chenf\AppData\Local\Temp\opencode\mpv-src\options.rst`）：

- `--cache=yes`（:5586）：启用缓存；最多使用 `--cache-secs` 指定的缓存时长，并受 `--demuxer-max-bytes` 限制，使已缓存数据可 seek。
- `--cache-secs=<seconds>`（:5599）：缓存激活时预取的音视频秒数；仅当缓存启用且该值比 `--demuxer-readahead-secs` **更大**时覆盖后者；默认值很高，实际通常受 `--demuxer-max-bytes` 限制，设置它是为了限制预读量。
- `--demuxer-readahead-secs=<seconds>`（:4429）：解复用器按时间戳预读的秒数（默认 1）；启用缓存时基本被忽略，实际取 `cache-secs` 与它的最大值（:4437-4438）。
- `--demuxer-max-bytes=<bytesize>`（:4339）：解复用器预读缓冲上限，达到任一限制即停止继续读取；接受 `KiB`/`MiB` 后缀。

因此基线取 `cache=yes`、`cache-secs=3`、`demuxer-readahead-secs=3`（两者相等，取最大后约 3 秒时间上限）、`demuxer-max-bytes=64MiB`（空间上限，约 3 秒 1080p 高码率或更长低码率视频的安全上界）。7 个选项均在 `player0.log` 中留有 `option ...` 设置行，且 `dump-options 0` 回读一致。

> **未在慢盘实测**：本机系统盘为 NVMe SSD（`MediaType = NVMe SSD`），且测试视频仅 10 秒/约 1 MB，缓存很可能会在播放早期把整个文件读入；因此只验证了参数设置/回读/日志生效，**未在机械硬盘或网络共享上实测预读行为、起播延迟、seek 延迟或缓存暂停**。

---

## 5. 实现要点（状态机与生命周期）

- **懒创建**：启动时两个面板只创建 `NativeView` 槽和应用子 HWND（不创建 mpv）；`select` 只修改 `selected` 状态；`play` 才 `Mpv::create`（`mpv_create` → `mpv_request_log_messages("v")` → 设置基线 + `wid` → `mpv_initialize` → 设 `volume=80`）并 `loadfile <path> replace`。
- **播放控制**：`pause` 用 `mpv_set_property("pause", MPV_FORMAT_FLAG)`，不释放文件/不销毁句柄；`stop` 发命令 `stop`（mpv 保持 idle，句柄和窗口保留以便下次播放）；`seek <秒>` 发 `seek <秒> absolute+exact`；`speed` 设 `speed`（UI 限定 0.5–2.0，越界命令报错）；`volume` 设 `volume`（0–100）；`mute` 设 `mute`（FLAG）。
- **切换文件**：`loadfile <新路径> replace`，并在每次播放时重设 `speed=1.0`、`mute=false`。
- **销毁**：先 `mpv_terminate_destroy`（阻塞直到核心销毁，文件/线程释放），再销毁应用子 HWND；面板标记 `destroyed`，视图不再为该槽渲染 `.native_view`（Rune 只隐藏并将容器停到 parking 窗口，不销毁槽）。`restore` 复用同一 `NativeView` 槽，下一次 `play` 重新创建 mpv。
- **Drop 顺序**：`Panel` 字段声明顺序为 `mpv` → `hwnd` → `slot`，保证普通退出/Drop 时先 `mpv_terminate_destroy`，再 `DestroyWindow` 子 HWND，最后释放 `NativeView`（容器销毁会级联销毁仍在的子窗口，顺序反了会留下悬空 mpv 目标窗口）。`AppState::Drop` 与 `quit` 命令都会显式走 `shutdown_all`。
- **事件/日志线程模型（spike 简化）**：`AppSpec::poll`（约每 80ms 一次 `tx.wake_after`）在 UI 线程调用 `mpv_wait_event(mpv, 0.0)` 排空事件并写 `logs/playerN.log`；同一线程发命令/读属性（mpv client API 这些调用线程安全）。生产实现应按计划改为每实例专用事件线程 + `mpv_observe_property`，并在 `mpv_terminate_destroy` 前确保没有线程并发访问同一句柄（`client.h:542-562` 明确该调用不能与同一上下文上的其他调用并发）。
- **窗口内浮层**：标题栏「Rune 下拉框」用 `El::anchored(..., Side::Bottom, Align::Start, 6.0)` 挂到根节点，向下覆盖视频顶部约 250×160 逻辑点；「原生菜单」按钮用 `Tx::popup_menu` 弹出 `PopupMenu::picker`（锚定在按钮下方，覆盖视频顶部）。
- **调试/自动化协议**：`--cmd-file` 逐行读入命令（`status`、`rects`、`select`、`play`、`pause`、`stop`、`seek`、`speed`、`volume`、`mute`、`destroy`、`restore`、`menu`、`native-menu`、`dump-options`、`quit`），结果与事件以 JSONL 追加到 `--report`；命令处理调用与 UI 按钮相同的 `AppState` 方法。

---

## 6. 实测结果

**最终运行**：`powershell -NoProfile -ExecutionPolicy Bypass -File spikes/mpv-native-view/scripts/verify.ps1`，时间 `2026-12-19T13:04:49`，运行目录：

```
C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\run-20261219-130449\
  commands.txt / report.jsonl / summary.txt / logs\player0.log / logs\player1.log
```

`summary.txt`：**81 条 PASS，0 条 FAIL，`RESULT: ALL CHECKS PASSED`**。测试媒体（ffmpeg 9.1 生成到 `...\mpv-native-view\media\`）：

- `clip.mp4`：640×360 testsrc2 30fps 10s + 440Hz sine AAC，H.264/AAC，1,090,966 字节
- `clip2.mkv`：480×270 testsrc 30fps 10s + 660Hz sine AAC，H.264/AAC，219,805 字节
- `clip3.webm`：480×270 testsrc2 30fps 10s + 880Hz sine Opus，VP9/Opus，883,779 字节

### 6.1 截图（PowerShell + `System.Drawing.CopyFromScreen`，DPI 感知后抓取窗口区域）

- `C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\shots\01-playing-clip.mp4.png`：只有 Player A 播放；视频帧（testsrc2 彩条/时间码 00:00:00.933）显示在左侧视频矩形内，控制条全部位于视频下方；Player B 显示 `mpv 未创建` 的深色空宿主窗口。
- `...\shots\02-two-players.png`：两个播放器同时显示不同视频帧（左 `clip.mp4` 时间码 2.867s，右 `clip3.webm` 时间码 1.300s，均带彩色测试图）。
- `...\shots\03-after-destroy-player1.png`：销毁 Player B 后，左侧仍播放 `clip.mp4`（1.700s 帧），右侧显示「播放器已销毁 · 复用同一 NativeView 槽，等待『重建播放器』」占位，按钮变为「重建播放器」。
- `...\shots\04-rune-dropdown-over-video.png`：Rune 画布内下拉框（粉色面板 + 三个选项）覆盖在正在播放的视频顶部，面板文字与选项完整可见，视频区域在面板周围正常显示（无穿透/无覆盖）。
- `...\shots\05-native-popup-menu-over-video.png`：Win32 原生弹出菜单（深色三项 + 勾选标记）覆盖在正在播放的视频顶部。
- `...\shots\06-after-resize-grow.png`：窗口从 1920×1260 放大到 2160×1380 物理像素后，视频帧随视频矩形放大并继续渲染，控制条跟随重排。

像素统计（采样视频 HWND 中央 60% 区域，避免黑边）：播放中 `MeanLuma≈127`、`StdLuma≈72.8`、`BrightFrac=1.0`、`ColorfulFrac≈0.99`；缩放后 `BrightFrac=1.0`。空/未播放时该区域为深色背景（亮度接近 0），对比明显。

### 6.2 关键命令与输出摘要（来自 `summary.txt` / `report.jsonl` 最终运行）

| 项目 | 命令/操作 | 实测输出 |
| --- | --- | --- |
| 启动/懒创建 | 启动后 `status`；`select 0 1`；再 `status 0` | 两个面板均 `mpv_created=false`；`select 0 1` 返回 `mpv_created=false`，`selected=1`、`selected_path=...clip2.mkv`，仍未创建 mpv |
| 首次播放 | `play 0`（clip.mp4） | 创建 mpv：`wid=0x8f0c4c`，`mpv_version=mpv v0.42.0-269-gafd386480`，`ffmpeg_version=N-129782-ga08586ab6`，`client_api_version=131079`；随后 `loaded_path=...clip.mp4`、`time_pos=0.4333`、`vo_configured=true`、`video_format=h264`、`hwdec_current=d3d11va`、`pause=false`、`speed=1.0`、`volume=80`、`mute=false` |
| 选项回读 | `dump-options 0` | 见 §4；`wid` 回读 `9374796` 等于 `0x8f0c4c`；`player0.log` 含 `option vo=gpu-next`、`option gpu-api=d3d11`、`option wid=...` 以及全部缓存基线选项行 |
| 截图/渲染 | 桌面截图 + 像素统计 | `VO: [gpu-next] 640x360 d3d11[nv12]`、`Using Direct3D 11 feature level 12_1`、`AO: [wasapi] 48000Hz stereo 2ch float`（WASAPI 默认设备成功打开）；视频区域 `BrightFrac=1.0`、`StdLuma≈72.8` |
| 暂停 | `pause 0 1`；等 0.9s；`status 0`；`pause 0 0` | `pause=true`，`time-pos` 冻结（`1.0667 -> 1.0667`）；`mpv_created=true`、文件仍加载；暂停期间独占打开 `clip.mp4` 失败（文件仍占用）；恢复后 `time-pos` 继续推进到 `1.4` |
| 精确 seek | 暂停下 `seek 0 6.5`（`seek 6.500 absolute+exact`） | `time-pos=6.5000`（与目标误差 < 0.01s，断言容差 0.25s） |
| 倍速 | `speed 0 1.5 / 0.5 / 1.0 / 2.0` | 属性回读分别为 `1.5 / 0.5 / 1.0 / 2.0`；1.5× 下 1.2s 墙钟时间 `time-pos` 推进 `1.933s`；`audio-pitch-correction` 回读 `yes`；`player0.log` 出现 `[v] autoaspeed: adding scaletempo2`、`[v] autoaspeed: removing audio speed filter`、再次 `[v] autoaspeed: adding scaletempo2`（`af` 属性回读为空串，不作为依据；**未做人耳听感验证**） |
| 音量/静音 | `volume 0 55`、`mute 0 1`、`mute 0 0`、`volume 0 80` | 回读 `volume=55.0`、`mute=true`、`mute=false`、`volume=80.0` |
| 播放中句柄 | 播放中独占打开 `clip.mp4` / `clip2.mkv` | 均为 `False`（失败，mpv 持有文件） |
| 停止释放 | `stop 0`；等 0.4s；独占打开与重命名 `clip.mp4` | 停止后 `idle=true`、`path=null`、`time-pos=null`，`mpv_created=true`（句柄/窗口保留，仅卸载文件）；独占打开 `True`，重命名往返 `True` |
| 切换释放 | `play 0 1`（mkv）播放中独占打开失败；切回 `play 0 0`（mp4）后测 mkv | 切换后旧文件 `clip2.mkv`：独占打开 `True`、重命名 `True`；新文件 `clip.mp4` 独占打开 `False`（被新播放占用） |
| 双实例共存 | `play 1 2`（webm） | 两实例同时 `mpv_created=true`、`vo_configured=true`、`time_pos` 推进；应用 HWND `0x8f0c4c` / `0xd08ec`、容器 HWND `0x5d0c40` / `0x3b0c9e` 均不同；两块视频区域像素均 `BrightFrac≈1.0`（左 `MeanLuma 126.7/Std 72.7`，右 `127.7/72.6`）；`speed 0 1.5` 后 Player A `speed=1.5`、Player B 仍 `1.0` |
| 销毁其一不影响另一 | `destroy 1`（Player B 正在播放 webm） | `had_mpv=true`、`had_hwnd=true`；`player1.log` 记录 `=== mpv_terminate_destroy begin ... ===` → `=== mpv_terminate_destroy returned ===`；旧 HWND `IsWindow=false`；`clip3.webm` 独占打开 `True`、重命名 `True`；Player A 仍加载 `clip.mp4` 且 `time-pos` 继续推进（`4.2333 -> 5.3333`），重载后截图仍渲染（`BrightFrac=1.0`） |
| Rune 下拉框覆盖视频 | `menu 0 open` → 截图 → `menu 0 close` | 见 `04-rune-dropdown-over-video.png`：面板覆盖视频顶部仍完整显示（Rune 对宿主 HWND 做区域裁剪） |
| 原生菜单覆盖视频 | `native-menu 0` → 1.1s 后截图 → 合成 Down/Enter | 见 `05-native-popup-menu-over-video.png`：Win32 菜单覆盖视频顶部；`report.jsonl` 记录 `native_menu_pick picked="a"`；菜单关闭后 `status 0` 正常响应 |
| 移动/缩放跟随 | `MoveWindow(60,40,1920,1260)` → `MoveWindow(140,90,2160,1380)` → 还原 | 缩放前窗口 1920×1260、Player A 应用 HWND 与容器 `left=101,top=241,897×742` 完全一致；放大后窗口 2160×1380、应用 HWND 与容器 `left=181,top=291,1017×862` 完全一致（宽 897→1017、高 742→862）；`dpi=144`、`rune_scale=1.5` 稳定；缩放后视频仍渲染（`BrightFrac=1.0`）；还原后再次匹配容器尺寸 |
| 销毁播放中实例 + 退出 | 播放中 `destroy 0`；`quit` | `had_mpv=true`、`had_hwnd=true`；`clip.mp4` 立即独占打开 `True`、重命名 `True`；`player0.log` 有 `mpv_terminate_destroy returned`；`quit` 后进程退出码 0；三个媒体文件均可独占打开且重命名往返成功 |

`report.jsonl` 中每个 `mpv_created` 事件都包含 `wid` 与全部 `options/*` 回读；`destroy_player` 事件记录 `mpv_terminate_destroy=true`。

### 6.3 mpv 日志节选（最终运行 `logs/player0.log` / `logs/player1.log`）

```
[v] vo/gpu-next/d3d11: Initializing GPU context 'd3d11'
[v] vo/gpu-next/d3d11: Using Direct3D 11 feature level 12_1
[v] vo/gpu-next/d3d11: Device Name: NVIDIA GeForce RTX 3060 Laptop GPU
[v] vo/gpu-next/win32: DPI detected from the new API: 144
[v] vo/gpu-next/d3d11: Using flip-model presentation
[v] vd: Looking at hwdec h264-d3d11va...
[v] vo/gpu-next: Loading hwdec driver 'd3d11va'
[v] ao: Trying audio driver 'wasapi'
[v] ao/wasapi: Selecting device '{...}' (... (Realtek(R) Audio))
[info] cplayer: AO: [wasapi] 48000Hz stereo 2ch float
[info] cplayer: VO: [gpu-next] 640x360 d3d11[nv12]
[v] autoaspeed: adding scaletempo2
[v] autoaspeed: removing audio speed filter
[v] autoaspeed: adding scaletempo2
[event] end-file error=0 reason=2
=== mpv_terminate_destroy begin handle=... ===
=== mpv_terminate_destroy returned ===
```

---

## 7. 已知坑与规避方式

1. **`--video` 参数与 Rune debug 工具参数冲突**：Rune debug 构建自带 headless 工具参数 `--video <out>`（帧导出，见 `RUNE_API_NOTES.md` §2.9 / `crates/rune-host/src/app/args.rs:258-259`）。spike 最初把媒体参数命名为 `--video`，结果 Rune 把它当作 headless 视频导出参数，窗口不显示且进程以退出码 0 直接结束（`report.jsonl` 只有 startup/container_attached）。**规避**：改为 `--media`；另外自定义参数不要用 `--snap`、`--script`、`--out`、`--tree`、`--size` 等 Rune 保留参数。
2. **airspace / Z 序**：经典 Win32 子 HWND 始终合成在 Rune GPU 画布之上（`native_view.rs:142-179` 注释与 `native_view/mod.rs:1-21`）。**规避**：所有控制条/状态/媒体选择放在视频矩形之外；需要覆盖视频的 Rune UI 用 `El::anchored`/popover/`Tx::popup_menu` 等会被记录为 `occluders` 的机制（Windows 后端 `backend.rs:462-626` 通过 `SetWindowRgn` 在宿主窗口上挖洞，本 spike 下拉框截图已验证）；不要指望普通透明容器或自绘元素自动盖过 native_view；`El::native_view_under` 对经典子 HWND 会自动降级为 `Above`（`native_view.rs:160-166`）。
3. **焦点与命中测试**：mpv 侧已关闭 `osc`、`input-default-bindings`、`input-vo-keyboard`、`input-cursor`，输入/焦点由 Rune 负责（`Rune NativeView` 文档：占用槽参与 Tab 顺序，进入时把平台焦点交给宿主子树）。但点击视频区域时鼠标事件落在应用子 HWND（`DefWindowProc`），在复杂快捷键场景下仍需确认 Rune 的焦点回收/快捷键路由是否满足要求（见 §8）。本 spike 未注册任何自定义视频命中测试；Rune 按钮与下拉框的命中区域在视频矩形之外，不受子 HWND 影响。
4. **DPI 与坐标系**：应用按 Rune 逻辑点布局，Windows 后端以物理像素同步 HWND 矩形；mpv 自己的 `vo/gpu-next/win32` 也检测到 DPI 144。外部 PowerShell 验证脚本若未声明 DPI awareness，`Screen.Bounds`/`GetWindowRect`/`CopyFromScreen` 会落在虚拟化的逻辑坐标（本机 1707×1067）而应用报告物理坐标（2560×1600），导致截图区域错位。**规避**：脚本开头调用 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`；比较矩形一律用同一坐标系。运行时 DPI 变化（跨不同缩放显示器）未实测，见 §8。
5. **多实例与销毁顺序**：每个播放器需要独立的 `NativeView` 槽、独立应用子 HWND、独立 `mpv_handle`；销毁时顺序必须是 `mpv_terminate_destroy` → 销毁应用子 HWND → 卸载 `.native_view`（或保留槽仅隐藏）。`mpv_terminate_destroy` 阻塞等待核心销毁，不要在另一线程还在 `mpv_wait_event` 时调用它（spike 在 UI 线程用 timeout=0 排空事件，无并发调用）。Rune 卸载 `native_view` 只隐藏并 park 容器，不清空应用子窗口；若直接把 `.native_view` 从视图移除而保留 mpv，容器会变隐藏但播放继续——本 spike 在销毁时显式销毁了 mpv + HWND。
6. **`keep-open=no` 下 EOF 会自动卸载文件**：10 秒测试片播放到末尾后 `idle-active=true`、`path/time-pos` 不可读、独占打开恢复成功（与 `stop` 表现相同）。自动化脚本若在长流程后测“播放中占用/画面像素”，必须先确认未 EOF 或重新 `loadfile`；本验证脚本因此在多个步骤前显式重载 `clip.mp4` 并等待 `eof != true`。
7. **停止/切换/销毁的句柄释放**：`stop` 保持 mpv 句柄和窗口仍然存在（不清空 `mpv_created`），只卸载文件；实测停止、`loadfile replace` 切换、`mpv_terminate_destroy` 与进程退出后，独占打开（`FileShare.None`）和重命名往返均成功。注意在缓存配置下小文件可能被提前读完并关闭底层文件句柄，验证占用应在文件仍处播放中段时做（脚本用 `time-pos > 0.3` 且未 EOF 后再测）。
8. **`af` 属性回读为空**：即使 `speed=1.5` 且日志已出现 `autoaspeed: adding scaletempo2`，`mpv_get_property_string("af")` 仍返回空串（spike status 里的 `af=` 为空）。**规避**：验证保音调用 `options/audio-pitch-correction` 回读 + mpv `-v` 日志中的 `scaletempo2` 行；不要用 `af` 属性或“听感”作结论。
9. **mpv 数值选项回读格式**：`options/volume-max`、`options/demuxer-readahead-secs`、`options/cache-secs` 回读为 `100.000000` / `3.000000`，`demuxer-max-bytes` 回读为字节数 `67108864`，`wid` 回读为十进制 `9374796`（不是十六进制）；比较时按数值解析。
10. **原生菜单与窗口 Z 序操作**：Win32 弹出菜单打开时，若外部脚本对菜单所有者窗口调用 `SetForegroundWindow`/`SetWindowPos(TOPMOST)`，可能使菜单被隐藏/关闭或提前触发 `on_pick(None)`；本验证脚本在菜单打开期间改用缓存的窗口矩形直接截图（`Save-WindowShotRaw`），不修改 Z 序。另一方面桌面有其他 agent 的窗口时，普通截图会被盖住，脚本在截图前将 spike 窗口置顶（`HWND_TOPMOST` + `SWP_NOACTIVATE`）并在像素统计前重新置顶。原生菜单按键盘选择也受前台焦点影响，脚本在 2.5s 内未收到 `native_menu_pick` 时回退发 Esc 关闭并验证 `picked=null` 也能收到回调。
11. **事件排空与日志量**：`mpv_request_log_messages("v")` 日志量较大（最终运行 `player0.log` 约 60 KB/10s 片段）；spike 每次 poll 最多消费 4000 个事件并 flush 日志文件，避免队列溢出（`MPV_EVENT_QUEUE_OVERFLOW=24`）。生产环境建议只订阅必要属性并降低日志级别。

---

## 8. 需人工验证项

- **倍速保音调听感**：仅验证 `audio-pitch-correction=yes` 回读、`speed` 属性 0.5/1.0/1.5/2.0 生效、日志出现 `autoaspeed: adding scaletempo2`；**没有做听感验证**，需人工用带明显音高的素材在 0.5×–2× 试听确认无变调/破音。
- **运行时 DPI 变化**：本机单显示器 150%（DPI 144）下验证了初始布局/缩放/移动与 mpv 检测 DPI；未在 100%/125%/150%/200% 多显示器之间拖动窗口、切换主显示器或最大化/全屏还原，需人工在多 DPI 显示器环境确认子 HWND 跟随、无模糊/错位与 `WM_DPICHANGED` 处理。
- **真实鼠标交互与焦点**：自动化通过 `--cmd-file` 调用与按钮相同的状态方法，未用真实鼠标逐个点击 Rune 按钮；原生菜单用合成键盘选择（`picked="a"`）。需人工点击视频区域后再按 Rune 快捷键/点击控制条，确认焦点回收与键盘路由正常；另需点击「Rune 下拉框」选项、拖动/滚动等交互。
- **真实第二 OS 窗口**：本 spike 用同一 Rune 窗口内两个 `NativeView` 槽模拟「主预览 + 查重窗口」；未使用 `App::window`/`App::shared_window` 创建第二个 OS 窗口。生产接入时需验证多窗口共享状态、分别销毁/关闭、主窗口关闭时第二窗口播放器的释放顺序。
- **慢盘/机械硬盘/网络盘实测**：`cache=yes`、`demuxer-readahead-secs=3`、`demuxer-max-bytes=64MiB`、`cache-secs=3` 只验证了设置与回读；需在慢速 HDD、USB 盘或 SMB/HTTP 源上实测 3 秒预读的起播/seek/卡顿表现与缓存上限是否合适，再决定是否最终定型。
- **Rune 浮层与视频的更多边界**：已验证 anchored 下拉框与原生菜单覆盖视频；未验证圆角裁剪（`radius`）、滚动视口裁剪、`El::modal` 自动隐藏宿主、`El::inert` 命中透传、窗口最小化/还原/遮挡时宿主隐藏等视觉效果。
- **音频设备差异**：本机 WASAPI shared 默认设备（Realtek）成功打开；未测独占模式、无声卡/远程桌面、蓝牙设备切换、多声道/不同采样率素材。
- **窗口关闭路径**：自动化通过 `destroy` + `quit` 验证了显式销毁与正常退出；未单独点窗口右上角 X 验证 `AppState::Drop` 的清理（代码已实现 Drop 调用 `shutdown_all` 并终止 mpv，但该路径未在自动化中覆盖）。

---

## 9. 复现清单

```powershell
# 镜像变量（仅当前进程）
$env:GIT_CONFIG_COUNT = "1"
$env:GIT_CONFIG_KEY_0 = "url.https://gh-proxy.com/https://github.com/.insteadOf"
$env:GIT_CONFIG_VALUE_0 = "https://github.com/"

cd D:\project\FrameShelf\spikes\mpv-native-view
cargo build
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 `
  -Dll C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll
```

- 可选环境变量：`FRAMESHELF_LIBMPV_DLL` 或 `FRAMESHELF_LIBMPV` 指定 DLL（`--dll` 优先级更高）。
- 复现时若 `C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll` 不存在，可从上述 shinchiro 镜像 URL 重新下载 `mpv-dev-x86_64-20261210-git-afd386480c.7z`，用系统自带 `tar.exe -xf` 解压（bsdtar 支持 7z）；或运行 `scripts/fetch-libmpv.ps1` 把同一份预编译包校验后暂存到 `target/libmpv/`（项目已改为使用该预编译包，见 `third_party/README.md`）。**仓库内不保存任何 DLL/二进制**。
- 产物位置：`C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\{media,shots,run-<时间戳>}`；仓库内仅 `spikes/mpv-native-view/`（源码/脚本/README）与 `docs/spikes/mpv-native-view.md`。
