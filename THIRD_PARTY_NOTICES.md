# 第三方组件与许可证声明（Third-Party Notices）

FrameShelf 自身以 **GPL-2.0-or-later** 发布，完整许可证全文见仓库根 `LICENSE`
（GNU General Public License v2）。本项目包含或依赖的第三方组件及其许可证如下；
随发布物分发的许可证原文位于 `licenses/`（会由 `scripts/build.ps1` 复制到
`dist/FrameShelf/licenses/`）。

> 登记原则：版本、提交与许可证未经本仓库实际核实的条目一律标注「待核实」，
> 不猜测版本号或哈希。

## 播放后端：第三方预编译 libmpv

FrameShelf 不自行编译 mpv / FFmpeg。随发布物分发的 `libmpv-2.dll` 是第三方发布的
预编译包（libmpv C API 的动态库，FFmpeg 等依赖已静态链接进该 DLL，不附带其他原生 DLL）。

| 项目 | 内容 |
| --- | --- |
| 提供方 | shinchiro（`shinchiro/mpv-winbuild-cmake`，CMake + MinGW-w64 交叉构建） |
| 发布 | release `20261210`，资产 `mpv-dev-x86_64-20261210-git-afd386480c.7z` |
| 归档 SHA-256 | `9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5` |
| `libmpv-2.dll` SHA-256 | `0cdea144d82472c0fa7b74e6184d30cbea123d2bcad9f4f8dec9bded4fccb62a` |
| mpv 版本 | `v0.42.0-269-gafd386480`（commit `afd386480c27e8556e9fdef503a9ca82ab754d4f`） |
| FFmpeg 版本 | `N-129782-ga08586ab6`（commit `a08586ab61540afbf523538f6896af8969a22483`） |
| 许可证 | mpv：GPL-2.0-or-later；包内 FFmpeg：`--enable-gpl --enable-version3`（未启用 `--enable-nonfree`），即 GPL-3.0-or-later；**组合后的 `libmpv-2.dll` 以及随它分发的 FrameShelf 按 GPLv3 条款分发** |
| 源码 | mpv / FFmpeg 的上述 commit；构建脚本 `mpv-winbuild-cmake` tag `20261210`（commit `75033c1e5b207aee88d0c44a5839331ba64dfb5d`）；由 `scripts/package-sources.ps1` 归档 |
| 核验状态 | 归档 SHA-256 与 GitHub Releases API 的 asset digest 一致，并已对本地下载副本复算；包内文件哈希由 `scripts/fetch-libmpv.ps1` 每次获取时校验；mpv / FFmpeg commit 由 GitHub API 解析。 |

### 需要注意的合规事项

- 提供方没有固定全部静态依赖的 commit。`third_party/libmpv-dependencies.md` 列出了
  `libmpv-2.dll` 静态链接的依赖、源码地址与固定情况，其中 46 项只取构建当时的上游默认分支；
  这些依赖的对应源码只能以上游在构建日期（2026-12-09/10）前后的版本为准。
- 各静态依赖的许可证尚未逐项核实，许可证文本也未全部归档。
- 发布前需要由维护者确认：组合作品按 GPLv3 分发、静态依赖源码的提供方式（随包归档或书面要约）
  是否可接受。相关说明见 `third_party/README.md` 与 `docs/RUST_REWRITE_PLAN.md` 2.4 节。

## 其他组件清单

| 组件 | 版本 | 许可证 | 源码获取地址 | 用途 | 核验状态 / 备注 |
| --- | --- | --- | --- | --- | --- |
| **Rune** | 0.0.1（git revision `60cc4d6173295bc40ed772d48fe60587ee4b1669`） | MIT | https://github.com/anomalyco/rune/tree/60cc4d6173295bc40ed772d48fe60587ee4b1669 | Rust 原生 GPU 渲染 UI 框架（窗口、控件、事件、`El::native_view` 宿主） | 版本/revision 已通过 `.rune-pin.json`、`Cargo.lock` 与上游 `Cargo.toml` 核实；许可证原文已归档：`licenses/rune/LICENSE`。Rune 的传递依赖（Cargo.lock 中全部 crate）仍待发布前统一补录 |
| **skia-safe / skia-bindings**（含 Skia） | `skia-safe` / `skia-bindings` 0.159.0（`Cargo.lock`） | wrapper MIT；Skia BSD-3-Clause | https://github.com/rust-skia/rust-skia ；https://skia.org/ | 图片解码、动图逐帧合成、缩放与 dHash 计算 | 版本已通过 `Cargo.lock` 核实；Skia 许可证原文见 `licenses/skia/LICENSE` |
| **rusqlite / libsqlite3-sys（bundled SQLite）** | `rusqlite` 0.44.0、`libsqlite3-sys` 0.41.0（`Cargo.lock`） | MIT；内嵌 SQLite 为 Public Domain | https://github.com/rusqlite/rusqlite | 资源库 SQLite 持久化（WAL 模式） | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/rusqlite/LICENSE`、`LICENSE-libsqlite3-sys` |
| **MediaInfo** | 26.10.0.0（`target/mediainfo/libmediainfo.dll` 文件版本；CLI 版本一致） | BSD-2-Clause | https://mediaarea.net/MediaInfo ；https://github.com/MediaArea/MediaInfo | 媒体元数据读取（时长、编码、分辨率等） | 版本与版权已通过 DLL VersionInfo 核实；许可证原文见 `licenses/mediainfo/LICENSE`；原生库及其依赖 DLL 由 `scripts/build.ps1` 一并复制 |
| **windows / windows-core**（windows-rs） | 0.101.0（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Win32 API 绑定（窗口、Shell/COM、回收站、文件对话框等） | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/windows-rs/license-mit`、`license-apache-2.0` |
| **image** | 0.25.10（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/image-rs/image | Shell 缩略图 JPEG 编码 | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/image/LICENSE-MIT`、`LICENSE-APACHE` |
| **serde / serde_json** | `serde` 1.0.230、`serde_json` 1.0.157（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/serde-rs/serde ；https://github.com/serde-rs/json | 配置/清单/模型序列化 | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/serde/`、`licenses/serde_json/` |
| **thiserror** | 2.0.21（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | 核心层错误类型派生 | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/thiserror/` |
| **libloading** | 0.9.1（`Cargo.lock`） | ISC | https://github.com/nagisa/rust_libloading | 动态加载 `libmpv-2.dll` / `libmediainfo.dll` | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/libloading/LICENSE` |

缩略图兜底使用的 `ffmpeg` / `ffprobe` 由用户自行安装（PATH 或设置中的 `ffmpegPath`），不随 FrameShelf 分发。

## 许可证原文索引（`licenses/`）

- `licenses/mpv/LICENSE.GPL` — mpv 的 GPLv2 全文（mpv 以 GPL-2.0-or-later 授权）
- `licenses/mpv/LICENSE.LGPL` — mpv 的 LGPLv2.1+ 全文（上游双许可选项）
- `licenses/mpv/Copyright` — mpv 版权与归属说明
- `licenses/ffmpeg/COPYING.GPLv2`、`COPYING.GPLv3`、`COPYING.LGPLv2.1`、`COPYING.LGPLv3`、`LICENSE.md` — FFmpeg 上游许可证文本（预编译包内的 FFmpeg 以 GPLv3 条款分发，`COPYING.GPLv3` 是随包必需文本）
- `licenses/rune/LICENSE` — Rune revision `60cc4d6173295bc40ed772d48fe60587ee4b1669` 的 MIT 许可证全文
- `licenses/skia/LICENSE` — Skia BSD-3-Clause 许可证文本
- `licenses/mediainfo/LICENSE` — MediaInfo BSD-2-Clause 许可证文本
- `licenses/rusqlite/LICENSE`、`LICENSE-libsqlite3-sys` — rusqlite / libsqlite3-sys MIT 许可证文本
- `licenses/windows-rs/license-mit`、`license-apache-2.0` — windows-rs 双许可证文本
- `licenses/image/LICENSE-MIT`、`LICENSE-APACHE` — image crate 双许可证文本
- `licenses/serde/`、`licenses/serde_json/`、`licenses/thiserror/` — 对应 crate 的 MIT / Apache-2.0 许可证文本
- `licenses/libloading/LICENSE` — libloading ISC 许可证文本

以上文件均从上游对应 commit 的源码/仓库原文复制，未作改写；来源与 SHA-256 见
`licenses/README.md`。

## 源码提供

预编译 libmpv 对应的 mpv / FFmpeg 源码、构建脚本（`mpv-winbuild-cmake`）、固定版本记录
（`third_party/versions.lock`）、静态依赖清单与许可证文本由 `scripts/package-sources.ps1`
归档到 `dist/sources/`，与随包的 `libmpv-2.dll` 一一对应。发布 `dist/FrameShelf/` 时须同时
提供 `dist/sources/`（或等效的书面源码提供方式）；静态链接的其他依赖按
`third_party/libmpv-dependencies.md` 提供。
