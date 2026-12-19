# 第三方组件与许可证声明（Third-Party Notices）

FrameShelf 自身以 **GPL-2.0-or-later** 发布，完整许可证全文见仓库根 `LICENSE`
（GNU General Public License v2）。本项目包含或依赖的第三方组件及其许可证如下；
随发布物分发的许可证原文位于 `licenses/`（会由 `scripts/build.ps1` 复制到
`dist/FrameShelf/licenses/`）。

> 登记原则：版本、提交与许可证未经本仓库实际核实的条目一律标注「待核实」，
> 不猜测版本号或哈希。本文件随依赖接入与原生库构建结果持续更新。

## 组件清单

| 组件 | 版本 | 许可证 | 源码获取地址 | 用途 | 核验状态 / 备注 |
| --- | --- | --- | --- | --- | --- |
| **mpv**（libmpv） | v0.42.0（commit `b0841e8c4d156b8403dc1876c4cbd9011eb583f3`） | GPL-2.0-or-later（本项目使用 `-Dgpl=true` 构建；上游亦支持 LGPL-2.1+ 构建） | https://github.com/mpv-player/mpv/tree/v0.42.0 ；源码归档见 `third_party/versions.lock` / `dist/sources/` | 视频/音频播放后端（libmpv C API，`libmpv-2.dll`） | 版本与 commit 已通过 GitHub API、镜像 `git ls-remote` 核实；许可证原文已归档：`licenses/mpv/LICENSE.GPL`、`licenses/mpv/LICENSE.LGPL`、`licenses/mpv/Copyright`。二进制尚未在本机构建（`versions.lock` 产物哈希为 `TBD`）。 |
| **FFmpeg** | n9.1（commit `74e4393595cf2b5857f0da925c4e0dd74ea306e5`） | GPL-2.0-or-later（`--enable-gpl`，未启用 `--enable-version3`；上游各库/组件另含 LGPL-2.1+ 部分） | https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz ；https://github.com/FFmpeg/FFmpeg/tree/n9.1 | 解复用、解码、滤镜、缩放与重采样（libavformat/libavcodec/libavfilter/libswscale/libswresample/libavutil，供 libmpv 使用） | 版本与 commit 已通过 GitHub API 与官方 `git.ffmpeg.org` GitWeb 核实；官方发布包与 `.asc` 签名可从 ffmpeg.org 获取；许可证原文已归档：`licenses/ffmpeg/COPYING.GPLv2`、`COPYING.GPLv3`、`COPYING.LGPLv2.1`、`COPYING.LGPLv3`、`LICENSE.md`。 |
| **Rune** | 0.0.1（git revision `60cc4d6173295bc40ed772d48fe60587ee4b1669`） | MIT | https://github.com/anomalyco/rune/tree/60cc4d6173295bc40ed772d48fe60587ee4b1669 | Rust 原生 GPU 渲染 UI 框架（窗口、控件、事件、`El::native_view` 宿主） | 版本/revision 已通过 `.rune-pin.json`、`Cargo.lock` 与上游 `Cargo.toml` 核实；许可证原文已归档：`licenses/rune/LICENSE`（MIT，Copyright (c) 2026 Anomaly）。Rune 的传递依赖许可证待发布前统一补录。 |
| **Skia**（经 `skia-safe` / Rune `rune-image`） | 待核实（当前 `Cargo.lock` 未包含） | BSD-3-Clause | https://skia.org/ ；https://github.com/rust-skia/rust-skia | 图片解码、动图逐帧合成、缩放与 dHash 计算 | 待核实：具体 `skia-safe` / Skia 版本与随附许可证文本待依赖接入后登记。 |
| **rusqlite**（bundled SQLite） | 待核实（当前 `Cargo.lock` 未包含） | MIT（rusqlite）；内嵌 SQLite 为 Public Domain | https://github.com/rusqlite/rusqlite | 资源库 SQLite 持久化（WAL 模式） | 待核实：版本待依赖接入后从 `Cargo.lock` 回填；rusqlite 与 SQLite 的许可证/来源说明待补齐。 |
| **MediaInfo** | 待核实（原生库/FFI 尚未接入；本机 CLI 26.10 仅用于参考，不代表可分发版本） | BSD-2-Clause | https://mediaarea.net/MediaInfo ；https://github.com/MediaArea/MediaInfo | 媒体元数据读取（时长、编码、分辨率等） | 待核实：将随 FFI 接入固定原生库版本并补齐许可证文本；当前 `licenses/` 尚未包含 MediaInfo 文本，`scripts/build.ps1` 在缺少 MediaInfo 原生库时会发出警告。 |
| **windows** crate（windows-rs） | 待核实（当前 `Cargo.lock` 未包含） | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Win32 API 绑定（窗口、Shell/COM、回收站、文件对话框、剪贴板等） | 待核实：版本待依赖接入后从 `Cargo.lock` 回填；许可证文本待补。 |

## 随 libmpv 分发的其他原生库

`scripts/build-libmpv.ps1` 成功构建后会把 `libmpv-2.dll` 及全部非系统运行时依赖 DLL
（例如 MSYS2 提供的 libplacebo、libass、MinGW 运行库等，以及 FFmpeg 的 `av*` DLL）
收集到 `target/libmpv/`，并在 `target/libmpv/SHA256SUMS.txt` 中记录哈希。
这些传递依赖的确切清单与版本目前为 **待核实**（尚未实际构建），首次构建成功后须在
本表补充其版本、许可证与源码地址，并把对应许可证原文加入 `licenses/`。

## 许可证原文索引（`licenses/`）

- `licenses/mpv/LICENSE.GPL` — mpv v0.42.0 的 GPLv2 全文（mpv 以 GPL-2.0-or-later 授权）
- `licenses/mpv/LICENSE.LGPL` — mpv v0.42.0 的 LGPLv2.1+ 全文（上游双许可选项）
- `licenses/mpv/Copyright` — mpv v0.42.0 版权与归属说明
- `licenses/ffmpeg/COPYING.GPLv2`、`COPYING.GPLv3`、`COPYING.LGPLv2.1`、`COPYING.LGPLv3`、`LICENSE.md` — FFmpeg n9.1 上游许可证文本
- `licenses/rune/LICENSE` — Rune revision `60cc4d6173295bc40ed772d48fe60587ee4b1669` 的 MIT 许可证全文

以上文件均从上游对应 commit 的源码/仓库原文复制，未作改写；来源与 SHA-256 见
`licenses/README.md`。

## GPLv2+ 源码提供

mpv 与 FFmpeg 的对应源码归档、构建说明、固定参数、补丁与许可证文本由
`scripts/package-sources.ps1` 归档到 `dist/sources/`，版本与 `third_party/versions.lock`
一一对应。发布 `dist/FrameShelf/` 时须同时提供 `dist/sources/`（或等效的书面源码
提供方式）。
