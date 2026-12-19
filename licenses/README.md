# 第三方许可证原文

本目录保存随 FrameShelf 分发的第三方许可证原文。所有文件均从上游对应提交的
源码归档或官方仓库原样复制，未做改写、删减或翻译。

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
- 来源：`raw.githubusercontent.com/anomalyco/rune/60cc4d6173295bc40ed772d48fe60587ee4b1669/LICENSE`
  （与上游 `Cargo.toml` 的 `license = "MIT"` 一致）
- 文件：
  - `rune/LICENSE` — MIT License，Copyright (c) 2026 Anomaly

> 随包分发的 `libmpv-2.dll` 是第三方预编译构建：mpv 按 GPL-2.0-or-later，其 FFmpeg
> 以 `--enable-gpl --enable-version3` 构建（GPL-3.0-or-later），因此 `COPYING.GPLv3`
> 是随包必需文本；其余 COPYING 文本一并保留以便核对各组件条款。
> 其余第三方组件（Skia、rusqlite、MediaInfo、windows crate，以及 libmpv 静态链接的
> 其他依赖）的许可证原文待相应依赖接入/版本固定后补充，见根目录
> `THIRD_PARTY_NOTICES.md` 与 `third_party/libmpv-dependencies.md`。

## 文件 SHA-256

```text
8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643  ffmpeg/COPYING.GPLv2
8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903  ffmpeg/COPYING.GPLv3
246041b6ecf9bc32d718a62c57877c78b5eb397b6467e74ed7ae2626ab189c30  ffmpeg/COPYING.LGPLv2.1
da7eabb7bafdf7d3ae5e9f223aa5bdc1eece45ac569dc21b3b037520b4464768  ffmpeg/COPYING.LGPLv3
e6dc72d5665a1ebd6dcc841de59278dad4ca77ecc47b03f1064a55c3e9ea8bb8  ffmpeg/LICENSE.md
bfe9ee4cceabcb8ecbfadf208d04156f73d801e6a57369a5606bb8341e204a23  mpv/Copyright
edaef632cbb643e4e7a221717a6c441a4c1a7c918e6e4d56debc3d8739b233f6  mpv/LICENSE.GPL
72b672113d642cbb8ef5dcc76938db801983c56e50b1400ab930f1a64d6dc8d9  mpv/LICENSE.LGPL
b1fe69afe2f6fe0884efc8936dab69bbdf3a319b3828a965ee1304fbd6a60021  rune/LICENSE
```
