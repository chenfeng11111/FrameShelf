# Phase 0 技术验证（spikes）

本目录存放 `docs/RUST_REWRITE_PLAN.md` Phase 0 的技术验证 demo。每个 spike 是一个**独立的 Cargo workspace**（各自带 `[workspace]` 表，不加入根 workspace），验证完成后：

- 结论与可复现步骤记录在 `docs/spikes/<name>.md`；
- 值得保留的代码在 Phase 1–4 迁入 `crates/` 对应 crate；
- 无法复用的 demo 可在 Phase 1 开始前删除。

所有依赖 Rune 的 spike 都使用与根 workspace 相同的 revision（见根 `Cargo.toml` 与 `.rune-pin.json`）。github.com 不可达时，执行 cargo 命令的 shell 需要先设置镜像环境变量，方法见 `docs/RUNE_API_NOTES.md` 1.2 节。

## 状态一览（2026-12-19）

| Spike | 目录 | 结论 | 结论记录 |
| --- | --- | --- | --- |
| 1 Rune 基础 UI 能力 | `rune-ui` | 可行；真实 IME 候选框、原生菜单显示、真实 GPU 帧率需人工验证 | `docs/spikes/rune-ui.md` |
| 2 libmpv 嵌入 `native_view` | `mpv-native-view` | 可行（使用预编译 libmpv 验证）；听感、运行时 DPI 变化、慢盘需人工验证 | `docs/spikes/mpv-native-view.md` |
| 3 Shell 缩略图 | `shell-thumbnail` | 可行；需在正式实现中恢复常驻单 STA 线程 | `docs/spikes/shell-thumbnail.md` |
| 4 图片 / 动图预览 | `image-preview` | 静态图与 GIF 可行；WebP / APNG / AVIF 未打通 | `docs/spikes/image-preview.md` |
| 4b WebP / APNG / AVIF 方案 | `animated-formats` | 可行：WebP + APNG 用 `image` crate；AVIF 用 `av1oxide`（+10.6 MiB）或 ffmpeg 兜底；`webp 0.3.1` 因 libwebp 1.3.1 的 CVE 不采用 | `docs/spikes/animated-formats.md` |
| 5 拖放与系统集成 | `drag-drop` | 可行；真实 explorer.exe 拖放需人工验证 | `docs/spikes/drag-drop.md` |
| 6a MediaInfo FFI | `mediainfo-ffi` | 可行 | `docs/spikes/mediainfo-ffi.md` |
| 6b 回收站 | `recycle-bin` | 可行 | `docs/spikes/recycle-bin.md` |
| 7 Rune headless 测试 | `crates/frameshelf-app/tests/headless_smoke.rs` | 可行（已并入根 workspace） | `docs/RUNE_API_NOTES.md` |

libmpv 自建流水线（`third_party/`、`scripts/build-libmpv.ps1`）已搭好，但本机缺少 MSYS2 MINGW64 工具链，尚未实际构建出 `libmpv-2.dll`；构建步骤见 `third_party/BUILDING.md`。
