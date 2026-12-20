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
- 各静态依赖的许可证已逐项补录：许可证原文与机器可读清单见 `licenses/libmpv-static/`
  （87 项组件、102 个许可证/声明文件，抓取日期 2026-12-20）。其中未固定版本的依赖按其
  上游默认分支当日 HEAD 抓取，无法保证与二进制构建时逐字节一致。
- 维护者确认记录（2026-12-20）：已认可 FrameShelf 随预编译 `libmpv-2.dll` 按 GPLv3 组合作品条款分发。
- 维护者确认记录（2026-12-20）：接受现状，不逐项固定/归档未固定版本静态依赖的源码；发布物保留
  `third_party/libmpv-dependencies.md` 中的上游仓库地址与构建日期说明，相关残余风险由维护者确认接受。
  相关说明见 `third_party/README.md`、`third_party/libmpv-dependencies.md` 与 `docs/RUST_REWRITE_PLAN.md` 2.4 节。

## 随包运行库：Microsoft Visual C++ Runtime（x64）

FrameShelf 的 `frameshelf.exe` 由 MSVC 工具链构建并动态链接 C++ 运行库，导入
`MSVCP140.dll` 与 `VCRUNTIME140.dll`，其中 `msvcp140.dll` 还依赖
`VCRUNTIME140_1.dll`。为保证便携目录在干净 Windows 10 2004+ / Windows 11 x64 上
无需预装 VC++ Redistributable 即可直接运行，`scripts/build.ps1` 会从本机 Visual Studio
的 VC Redist 目录复制以下未修改的 x64 运行库到 `dist/FrameShelf/` 根目录：

- `msvcp140.dll`
- `vcruntime140.dll`
- `vcruntime140_1.dll`

当前构建随附版本：`14.44.35211.0`（Visual Studio 2022，VC Redist `14.44.35112`）。
许可证：Microsoft Visual C++ Redistributable 许可条款；官方可再发行组件与可分发代码清单见
<https://aka.ms/vs/17/release/vc_redist.x64.exe>、<https://aka.ms/vs/17/redist.txt>；
说明见 `licenses/msvc-runtime/README.md`。Windows 10 2004+ / Windows 11 的 Universal CRT
（`api-ms-win-crt-*.dll`）属于操作系统组件，不随包分发。

## 其他组件清单

| 组件 | 版本 | 许可证 | 源码获取地址 | 用途 | 核验状态 / 备注 |
| --- | --- | --- | --- | --- | --- |
| **Rune** | 0.0.1（git revision `60cc4d6173295bc40ed772d48fe60587ee4b1669`） | MIT；内嵌字体 OFL-1.1 | https://github.com/anomalyco/rune/tree/60cc4d6173295bc40ed772d48fe60587ee4b1669 | Rust 原生 GPU 渲染 UI 框架（窗口、控件、事件、`El::native_view` 宿主） | 版本/revision 已通过 `.rune-pin.json`、`Cargo.lock` 与上游 `Cargo.toml` 核实；许可证与随附声明归档于 `licenses/rune/`；全部传递依赖（140 个 crate）见 `licenses/rust-dependencies/` |
| **skia-safe / skia-bindings**（含 Skia） | `skia-safe` / `skia-bindings` 0.159.0（`Cargo.lock`） | wrapper MIT；Skia BSD-3-Clause | https://github.com/rust-skia/rust-skia ；https://skia.org/ | 图片解码、动图逐帧合成、缩放与 dHash 计算 | 版本已通过 `Cargo.lock` 核实；Skia 许可证原文见 `licenses/skia/LICENSE` |
| **rusqlite / libsqlite3-sys（bundled SQLite）** | `rusqlite` 0.44.0、`libsqlite3-sys` 0.41.0（`Cargo.lock`） | MIT；内嵌 SQLite 为 Public Domain | https://github.com/rusqlite/rusqlite | 资源库 SQLite 持久化（WAL 模式） | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/rusqlite/LICENSE`、`LICENSE-libsqlite3-sys` |
| **MediaInfo** | 26.10.0.0（`target/mediainfo/libmediainfo.dll` 文件版本；CLI 版本一致） | BSD-2-Clause | https://mediaarea.net/MediaInfo ；https://github.com/MediaArea/MediaInfo | 媒体元数据读取（时长、编码、分辨率等） | 版本与版权已通过 DLL VersionInfo 核实；许可证原文见 `licenses/mediainfo/LICENSE`；原生库及其依赖 DLL 由 `scripts/build.ps1` 一并复制 |
| **windows / windows-core**（windows-rs） | 0.101.0（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Win32 API 绑定（窗口、Shell/COM、回收站、文件对话框等） | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/windows-rs/license-mit`、`license-apache-2.0` |
| **image** | 0.25.10（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/image-rs/image | Shell 缩略图 JPEG 编码 | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/image/LICENSE-MIT`、`LICENSE-APACHE` |
| **serde / serde_json** | `serde` 1.0.230、`serde_json` 1.0.157（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/serde-rs/serde ；https://github.com/serde-rs/json | 配置/清单/模型序列化 | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/serde/`、`licenses/serde_json/` |
| **thiserror** | 2.0.21（`Cargo.lock`） | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror | 核心层错误类型派生 | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/thiserror/` |
| **libloading** | 0.9.1（`Cargo.lock`） | ISC | https://github.com/nagisa/rust_libloading | 动态加载 `libmpv-2.dll` / `libmediainfo.dll` | 版本已通过 `Cargo.lock` 核实；许可证原文见 `licenses/libloading/LICENSE` |

视频缩略图兜底复用随包分发的 `libmpv-2.dll`（内置 FFmpeg）截帧，不再依赖用户自行安装的外部 `ffmpeg` / `ffprobe`。

## 许可证原文索引（`licenses/`）

- `licenses/mpv/LICENSE.GPL` — mpv 的 GPLv2 全文（mpv 以 GPL-2.0-or-later 授权）
- `licenses/mpv/LICENSE.LGPL` — mpv 的 LGPLv2.1+ 全文（上游双许可选项）
- `licenses/mpv/Copyright` — mpv 版权与归属说明
- `licenses/ffmpeg/COPYING.GPLv2`、`COPYING.GPLv3`、`COPYING.LGPLv2.1`、`COPYING.LGPLv3`、`LICENSE.md` — FFmpeg 上游许可证文本（预编译包内的 FFmpeg 以 GPLv3 条款分发，`COPYING.GPLv3` 是随包必需文本）
- `licenses/rune/LICENSE` — Rune revision `60cc4d6173295bc40ed772d48fe60587ee4b1669` 的 MIT 许可证全文
- `licenses/rune/THIRD_PARTY_NOTICES.md`、`rune-a11y-THIRD_PARTY_NOTICES.md`、`fonts/` — Rune 随附第三方声明与字体 OFL 文本
- `licenses/rust-dependencies/README.md`、`manifest.json` 及 `<crate>-<version>/` — Rust 第三方依赖（140 个 crate）许可证原文索引与清单
- `licenses/skia/LICENSE` — Skia BSD-3-Clause 许可证文本；`licenses/skia/LICENSE-rust-skia` — rust-skia wrapper MIT 文本
- `licenses/mediainfo/LICENSE` — MediaInfo BSD-2-Clause 许可证文本
- `licenses/rusqlite/LICENSE`、`LICENSE-libsqlite3-sys` — rusqlite / libsqlite3-sys MIT 许可证文本
- `licenses/windows-rs/license-mit`、`license-apache-2.0` — windows-rs 双许可证文本
- `licenses/image/LICENSE-MIT`、`LICENSE-APACHE` — image crate 双许可证文本
- `licenses/serde/`、`licenses/serde_json/`、`licenses/thiserror/` — 对应 crate 的 MIT / Apache-2.0 许可证文本
- `licenses/libmpv-static/README.md`、`manifest.json` 及 `<dep>/` — libmpv 静态链接依赖（87 项）许可证原文索引与来源/哈希清单
- `licenses/libloading/LICENSE` — libloading ISC 许可证文本

以上文件均从上游对应 commit 的源码/仓库原文复制，未作改写；来源与 SHA-256 见
`licenses/README.md`。

## 源码提供

预编译 libmpv 对应的 mpv / FFmpeg 源码、构建脚本（`mpv-winbuild-cmake`）、固定版本记录
（`third_party/versions.lock`）、静态依赖清单与许可证文本由 `scripts/package-sources.ps1`
归档到 `dist/sources/`，与随包的 `libmpv-2.dll` 一一对应；`scripts/build.ps1` 每次构建前
刷新该源码包并将其包含在便携目录的 `dist/FrameShelf/sources/` 中（`sources/SHA256SUMS`
记录全部文件哈希），发布 `dist/FrameShelf/` 即自带对应源码。静态链接的其他依赖按
`third_party/libmpv-dependencies.md` 提供对应源码（固定版本可从表列源码地址获取，未固定
版本以上游仓库构建日期前后的版本为准；维护者已确认（2026-12-20）接受不逐项固定/归档
静态依赖源码的现状，残余风险由维护者确认接受）。
