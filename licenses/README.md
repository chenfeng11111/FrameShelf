# 第三方许可证原文

本目录保存随 FrameShelf 分发的第三方许可证原文。除 MediaInfo 取自本机随安装包附带的
LICENSE 外，其余均从 Cargo.lock 锁定版本的 crates.io 包或上游源码归档中复制，未做改写、
删减或翻译（Skia 使用上游 BSD-3-Clause 标准文本）。

## mpv v0.42.0-269-gafd386480

- 上游：https://github.com/mpv-player/mpv/tree/afd386480c27e8556e9fdef503a9ca82ab754d4f
- 固定提交：`afd386480c27e8556e9fdef503a9ca82ab754d4f`（随包预编译 libmpv 自报版本 `v0.42.0-269-gafd386480`）
- 来源：上述提交的源码归档 `mpv-afd386480c27e8556e9fdef503a9ca82ab754d4f.tar.gz`
  （SHA-256 `9800478bc34bc075f986cbac1578ed494c28c26ef4608907f60469d3d33302ef`）
  中的原文件；已与本目录现有副本逐字节比对一致。
- 文件：
  - `mpv/LICENSE.GPL` — GNU GPL v2 全文（mpv 项目整体按 GPL-2.0-or-later 授权）
  - `mpv/LICENSE.LGPL` — GNU LGPL v2.1 全文（mpv 上游的 LGPL 构建选项）
  - `mpv/Copyright` — mpv 版权与文件归属说明

## FFmpeg N-129782-ga08586ab6

- 上游：https://github.com/FFmpeg/FFmpeg/tree/a08586ab61540afbf523538f6896af8969a22483
- 固定提交：`a08586ab61540afbf523538f6896af8969a22483`（随包预编译 libmpv 自报版本 `N-129782-ga08586ab6`）
- 来源：上述提交的源码归档 `ffmpeg-a08586ab61540afbf523538f6896af8969a22483.tar.gz`
  （SHA-256 `521849f1aebd1ef21940c011b23a87ce9ff81ec8fcdb576dc21eb832e472fe53`）
  中的原文件；已与本目录现有副本逐字节比对一致。
- 文件：
  - `ffmpeg/COPYING.GPLv2` — GNU GPL v2 全文
  - `ffmpeg/COPYING.GPLv3` — GNU GPL v3 全文
  - `ffmpeg/COPYING.LGPLv2.1` — GNU LGPL v2.1 全文
  - `ffmpeg/COPYING.LGPLv3` — GNU LGPL v3 全文
  - `ffmpeg/LICENSE.md` — FFmpeg 上游许可证说明（各库默认 LGPL，启用 `--enable-gpl`
    后受 GPL 约束等）

## Rune 0.0.1

- 上游：https://github.com/anomalyco/rune/tree/60cc4d6173295bc40ed772d48fe60587ee4b1669
- 固定 revision：`60cc4d6173295bc40ed772d48fe60587ee4b1669`（`.rune-pin.json`、`Cargo.lock`）
- 来源：上游 `LICENSE`（与上游 `Cargo.toml` 的 `license = "MIT"` 一致）
- 文件：
  - `rune/LICENSE` — MIT License，Copyright (c) 2026 Anomaly
  - `rune/THIRD_PARTY_NOTICES.md` — Rune 上游随附的第三方组件与资源声明（含字符资源、Win32 绑定等）
  - `rune/rune-a11y-THIRD_PARTY_NOTICES.md` — `rune-a11y` 衍生素材（AccessKit / Chromium / kurbo）声明
  - `rune/fonts/Inter-LICENSE.txt`、`rune/fonts/IBMPlexMono-LICENSE.txt` — Rune 内嵌字体 SIL OFL 1.1

## Rust 传递依赖（Cargo.lock，140 个 crate）

- 范围：`x86_64-pc-windows-msvc` 目标实际构建的全部第三方 crate（含 Rune 工作区 crate 及其传递依赖）。
- 生成：`scripts/update-rust-licenses.ps1` 离线读取 `cargo metadata --offline --locked`，把每个包源码内随附的许可证原文复制到 `rust-dependencies/<name>-<version>/`。
- 索引：`rust-dependencies/README.md`（人读表格）与 `rust-dependencies/manifest.json`（版本、SPDX 许可证、仓库、文件清单），逐文件来源与哈希以 manifest 为准。
- 完整性：manifest 中 140 个 crate 均有许可证表达式和至少一份许可证文件；Rune 工作区 crate 共享 `rune/LICENSE`，`skia-safe` / `skia-bindings` 使用 `skia/LICENSE-rust-skia`。

## MediaInfo 26.10.0.0

- 上游：https://mediaarea.net/MediaInfo ；https://github.com/MediaArea/MediaInfo
- 版本：`libmediainfo.dll` 文件版本 `26.10.0.0`（Copyright (C) 2002-2025 MediaArea.net SARL）
- 文件：
  - `mediainfo/LICENSE` — BSD 2-Clause License

## Skia / skia-safe 0.159.0

- 上游：https://skia.org/ ；https://github.com/rust-skia/rust-skia
- 版本：`skia-safe` / `skia-bindings` 0.159.0（Cargo.lock）
- 许可证：Skia 为 BSD-3-Clause；`skia-safe` / `skia-bindings` wrapper 为 MIT
- 文件：
  - `skia/LICENSE` — Skia BSD-3-Clause 许可证文本
  - `skia/LICENSE-rust-skia` — `skia-safe` / `skia-bindings` wrapper 的 MIT 许可证文本（取自上游 rust-skia）

## libmpv 静态链接依赖（87 项）

- 范围：`third_party/libmpv-dependencies.md` 列出的 87 项组件（含 mpv、FFmpeg、x265 变体与 `opus-dnn` 模型数据）。
- 归档：`libmpv-static/<dep>/` 保存上游许可证原文；`libmpv-static/README.md` 列出每项许可证与来源，`libmpv-static/manifest.json` 记录固定情况、抓取日期、来源 URL/ref 与 SHA-256。
- 固定版本：mpv / FFmpeg 来自固定 commit 源码归档；其余按 `third_party/libmpv-dependencies.md` 标注的 tag/分支或上游默认分支 HEAD 抓取，未固定项无法保证与二进制构建时逐字节一致。
- `third_party/libmpv-dependencies.md` 中未逐项固定的静态依赖：维护者已确认（2026-12-20）接受现状，不逐项固定/归档其源码，保留上游仓库地址与构建日期说明，残余风险由维护者确认接受。

## Microsoft Visual C++ Runtime（x64）

- 随包文件：`dist/FrameShelf/msvcp140.dll`、`vcruntime140.dll`、`vcruntime140_1.dll`（从本机 Visual Studio VC Redist 目录复制，未修改；当前版本 `14.44.35211.0`）。
- 说明：`msvc-runtime/README.md` — 来源、版本、官方可再发行组件与许可说明。
- 许可：Microsoft Visual C++ Redistributable 许可条款（可分发代码清单见 <https://aka.ms/vs/17/redist.txt>）。

## rusqlite / libsqlite3-sys

- 上游：https://github.com/rusqlite/rusqlite
- 版本：`rusqlite` 0.44.0、`libsqlite3-sys` 0.41.0（Cargo.lock）
- 文件：
  - `rusqlite/LICENSE` — MIT License（Copyright (c) 2014 The rusqlite developers）
  - `rusqlite/LICENSE-libsqlite3-sys` — `libsqlite3-sys` 包内 MIT License

## windows / windows-core（windows-rs）0.101.0

- 上游：https://github.com/microsoft/windows-rs
- 版本：`windows` / `windows-core` 0.101.0（Cargo.lock）
- 文件：
  - `windows-rs/license-mit` — MIT License
  - `windows-rs/license-apache-2.0` — Apache License 2.0

## image 0.25.10

- 上游：https://github.com/image-rs/image
- 版本：0.25.10（Cargo.lock）
- 文件：
  - `image/LICENSE-MIT` — MIT License
  - `image/LICENSE-APACHE` — Apache License 2.0

## serde / serde_json / thiserror / libloading

- `serde` 1.0.230：`serde/LICENSE-MIT`、`serde/LICENSE-APACHE`
- `serde_json` 1.0.157：`serde_json/LICENSE-MIT`、`serde_json/LICENSE-APACHE`
- `thiserror` 2.0.21：`thiserror/LICENSE-MIT`、`thiserror/LICENSE-APACHE`
- `libloading` 0.9.1：`libloading/LICENSE`（ISC License）

> 随包分发的 `libmpv-2.dll` 是第三方预编译构建：mpv 按 GPL-2.0-or-later，其 FFmpeg
> 以 `--enable-gpl --enable-version3` 构建（GPL-3.0-or-later），因此 `COPYING.GPLv3`
> 是随包必需文本；其余 COPYING 文本一并保留以便核对各组件条款。
> Rune 的传递依赖与 libmpv 静态链接依赖的许可证原文现已分别归档于
> `rust-dependencies/` 与 `libmpv-static/`；维护者已确认（2026-12-20）按 GPLv3 组合条款分发，
> 并接受不逐项固定/归档未固定静态依赖源码的现状（见根目录 `THIRD_PARTY_NOTICES.md` 与
> `third_party/README.md`）。

## 文件 SHA-256

原有许可证文件列表如下；`rust-dependencies/` 与 `libmpv-static/` 下每个文件的
SHA-256 记录在各自目录的 `manifest.json` 中。新增共享文件：
`69d456bfbaa658332aa83a20f9a3916782a937bbd19c121b5f72931e145b3e3e  rune/THIRD_PARTY_NOTICES.md`、
`9d913071222ef70d1c88f162256ff5b0e487eca5cfa70672f06ade2931828966  rune/rune-a11y-THIRD_PARTY_NOTICES.md`、
`262481e844521b326f5ecd053e59b98c8b2da78c8ee1bdbb6e8174305e54935a  rune/fonts/Inter-LICENSE.txt`、
`7e6b2818edbd8f6a01ae80641cc8f16a51080d08fb4e532be3a0b6f74adb07da  rune/fonts/IBMPlexMono-LICENSE.txt`、
`4b33ed5b329a3a79eb1243fd91373c68b0ae0b9df7503bfc50d0c5253adf1b9a  skia/LICENSE-rust-skia`。

```text
8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643  ffmpeg/COPYING.GPLv2
8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903  ffmpeg/COPYING.GPLv3
246041b6ecf9bc32d718a62c57877c78b5eb397b6467e74ed7ae2626ab189c30  ffmpeg/COPYING.LGPLv2.1
da7eabb7bafdf7d3ae5e9f223aa5bdc1eece45ac569dc21b3b037520b4464768  ffmpeg/COPYING.LGPLv3
e6dc72d5665a1ebd6dcc841de59278dad4ca77ecc47b03f1064a55c3e9ea8bb8  ffmpeg/LICENSE.md
0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594  image/LICENSE-APACHE
c77a4cf9da729987d0fe7ccd811e3bd27393914ddf3d23467c18cc22954513b3  image/LICENSE-MIT
b29f8b01452350c20dd1af16ef83b598fea3053578ccc1c7a0ef40e57be2620f  libloading/LICENSE
a8f0db97f62dbcff8e30edd5cac0f48a4b702bfa55f52b71214f9639133358af  mediainfo/LICENSE
bfe9ee4cceabcb8ecbfadf208d04156f73d801e6a57369a5606bb8341e204a23  mpv/Copyright
edaef632cbb643e4e7a221717a6c441a4c1a7c918e6e4d56debc3d8739b233f6  mpv/LICENSE.GPL
72b672113d642cbb8ef5dcc76938db801983c56e50b1400ab930f1a64d6dc8d9  mpv/LICENSE.LGPL
b1fe69afe2f6fe0884efc8936dab69bbdf3a319b3828a965ee1304fbd6a60021  rune/LICENSE
c10c1f27337546471e5f7e4e97fdd398b35b9d4e126115dcd22de8d8e65abf6f  rusqlite/LICENSE
c10c1f27337546471e5f7e4e97fdd398b35b9d4e126115dcd22de8d8e65abf6f  rusqlite/LICENSE-libsqlite3-sys
62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a  serde/LICENSE-APACHE
23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3  serde/LICENSE-MIT
62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a  serde_json/LICENSE-APACHE
23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3  serde_json/LICENSE-MIT
3ea6e783b326196020c24275c4908e92886cc1cd620f5034aa6ecc12d0424a6b  skia/LICENSE
62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a  thiserror/LICENSE-APACHE
23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3  thiserror/LICENSE-MIT
c16f8dcf1a368b83be78d826ea23de4079fe1b4469a0ab9ee20563f37ff3d44b  windows-rs/license-apache-2.0
c2cfccb812fe482101a8f04597dfc5a9991a6b2748266c47ac91b6a5aae15383  windows-rs/license-mit
```
