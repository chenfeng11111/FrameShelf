# Spike 2：libmpv 嵌入 Rune `El::native_view`（Windows 子 HWND）

独立 Cargo workspace（`edition = "2024"`，不加入根 workspace），固定 Rune revision
`60cc4d6173295bc40ed772d48fe60587ee4b1669`。结论与实测记录见
`docs/spikes/mpv-native-view.md`。

## 做了什么

- `El::native_view(&NativeView)` 在 Rune 布局里划出视频矩形；应用通过
  `NativeView::window_handle()` 取到 Rune 容器 HWND，在其内创建应用自建子窗口
  （窗口类 `FrameShelfMpvHost`），再把该子 HWND 作为 `wid` 传给 libmpv（`libloading` 动态加载 +
  手写最小 FFI）。
- 两个独立播放器槽（主预览 Player A + 查重窗口 Player B）同屏存在，各自持有
  `NativeView` 槽、应用子 HWND 与 `mpv_handle`。
- 选中媒体不创建 mpv；点击「播放」才 `mpv_create`/`mpv_initialize`/`loadfile`；
  `pause` 只改属性；`stop` 执行 `stop` 卸载文件；销毁调用 `mpv_terminate_destroy` 后销毁子 HWND。
- 控制条全部在视频矩形之外；`gpu-next` + `gpu-api=d3d11` + `hwdec=auto-safe`；
  `osc=no`、`osd-level=0`、`input-default-bindings=no`、`input-vo-keyboard=no`、`input-cursor=no`。
- 顶部「Rune 下拉框」是 Rune 画布内 anchored 浮层（覆盖视频顶部，验证 Rune 对宿主 HWND 的
  occluder 挖洞）；「原生菜单」用 `Tx::popup_menu` 弹出 Win32 菜单（同样覆盖视频）。
- 慢盘缓存基线：`cache=yes`、`demuxer-readahead-secs=3`、`demuxer-max-bytes=64MiB`、`cache-secs=3`。

## 前置

- libmpv DLL：通过 `--dll <path>` 或环境变量 `FRAMESHELF_LIBMPV_DLL`（也接受
  `FRAMESHELF_LIBMPV`）传入；默认尝试 `target/libmpv/libmpv-2.dll`。
  **不把任何 DLL/二进制放进仓库**。本机实验使用临时目录里的预编译包
  `C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll`（shinchiro/mpv-winbuild-cmake
  `mpv-dev-x86_64-20261210-git-afd386480c.7z`，spike 执行时仅用于验证；项目后续已改为固定使用
  同一份预编译包，见 `third_party/README.md`）。
- 测试媒体：`scripts/verify.ps1` 用 ffmpeg 在临时目录生成 10 秒带音轨的
  `clip.mp4` / `clip2.mkv` / `clip3.webm`（路径见下）。
- github.com 不可达时，执行 cargo 前在当前 PowerShell 进程设置镜像变量（不写 git 配置）：

  ```powershell
  $env:GIT_CONFIG_COUNT = "1"
  $env:GIT_CONFIG_KEY_0 = "url.https://gh-proxy.com/https://github.com/.insteadOf"
  $env:GIT_CONFIG_VALUE_0 = "https://github.com/"
  ```

## 构建与运行

```powershell
cd D:\project\FrameShelf\spikes\mpv-native-view
cargo build

# 交互 demo（--media 可重复；默认取临时目录 media/clip*.{mp4,mkv,webm}）
.\target\debug\mpv-native-view.exe `
  --dll C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll `
  --media C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\media\clip.mp4 `
  --media C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\media\clip2.mkv `
  --media C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\media\clip3.webm
```

> 注意：媒体参数叫 `--media` 而不是 `--video`——Rune debug 构建的内置工具参数保留了
> `--video <out>`（headless 帧导出），会把 `--video` 吞掉并直接退出（退出码 0）。

其他参数：`--cmd-file <path>`、`--report <path>`、`--log-dir <path>`。

## 自动化验证

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1
```

脚本会在 `C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\` 下创建
`media/`、`shots/*.png`、`run-<时间戳>/{commands.txt,report.jsonl,summary.txt,logs/player*.log}`，
逐项检查并输出 PASS/FAIL。验证期间会把 spike 窗口临时置顶（桌面有其他 agent 的窗口）。

脚本通过 `--cmd-file` / `--report` 驱动 UI 同一套动作方法（命令：`status`、`rects`、`select`、
`play`、`pause`、`stop`、`seek`、`speed`、`volume`、`mute`、`destroy`、`restore`、`menu`、
`native-menu`、`dump-options`、`quit`）。`report.jsonl` 每行一个 JSON 对象，带
`RESULT` 语义的 `type=result` 行与 `type=event` 行。

## 目录

- `src/main.rs`：Rune 视图、状态、命令文件驱动、mpv 播放器动作与报告。
- `src/mpv.rs`：libloading + 手写 libmpv FFI（对照 mpv v0.42.0 `include/mpv/client.h`）、
  选项基线、属性读写、事件/日志排空、`mpv_terminate_destroy`。
- `src/win.rs`：应用自建子 HWND 的创建/随容器尺寸调整/销毁与 Win32 查询封装。
- `scripts/verify.ps1`：端到端验证脚本。
