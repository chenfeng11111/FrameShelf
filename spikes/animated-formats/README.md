# animated-formats spike（WebP / APNG / AVIF 动图解码）

独立 Cargo workspace（edition 2024，不进根 workspace）。验证 Phase 0 Spike 4
遗留的 WebP / APNG / AVIF 动图解码方案，并统一套用旧版限额策略（300 帧 /
256 MiB RGBA 帧预算 / 长边 2048 / 时长 `<20 ms -> 100 ms`、`>60000 ms -> 60000 ms`）。

结论与实测数据见 `docs/spikes/animated-formats.md`。

## 依赖（版本锁定）

- `rune-image` / `rune-webp` / `rune-codecs`：`https://github.com/anomalyco/rune`，
  rev `60cc4d6173295bc40ed772d48fe60587ee4b1669`
- `image = "=0.25.10"`（`webp` + `png`；`avif-native` 为可选 feature，本机不可构建）
- `png = "=0.18.1"`（CLI 写出 PNG 帧）
- `webp = "=0.3.1"`（libwebp FFI；解析到 `libwebp-sys 0.9.6`，vendored libwebp 1.3.1）
- `av1oxide = "=0.6.2"`（纯 Rust AVIF/AVIS 解码器）

## 测试素材（不放进仓库）

素材全部生成到 `C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media\`
（可用环境变量 `ANIMATED_FORMATS_MEDIA` 或命令行参数改目录）。需要 PATH 中有
`ffmpeg` / `ffprobe`（本次实测 9.1）。

```powershell
# 如 cargo 需要访问 GitHub：
$env:GIT_CONFIG_COUNT="1"
$env:GIT_CONFIG_KEY_0="url.https://gh-proxy.com/https://github.com/.insteadOf"
$env:GIT_CONFIG_VALUE_0="https://github.com/"

# 生成全部素材（ffmpeg 编码 + Rust 侧补丁 WebP/APNG 的 disposal/blend/时长/循环）
cargo run --release --bin make_assets -- C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media
# 或者： .\scripts\gen-media.ps1
```

生成的文件：

| 文件 | 说明 |
| --- | --- |
| `still_lossless.webp` / `still_lossy.webp` / `still_alpha.webp` | 静态 WebP（无损 / 有损 / 无损带 alpha 128） |
| `anim_lossless.webp` / `anim_lossy.webp` | 160x120×10 帧，200 ms，左侧 80 列 alpha=128，帧为子矩形覆盖（blend none） |
| `anim_mixed.webp` | 由 `anim_lossless.webp` 补丁而来：帧 1/4 blend over，帧 2/3 dispose background，时长 `200,10,60001,15,0,200,...`，ANIM loop=2，背景透明 |
| `anim_mixed_bgwhite.webp` | 同上但 ANIM 背景保持 opaque white（用于复现 rune-webp 默认背景色坑） |
| `anim.apng` / `anim_mixed.apng` | 同尺寸 APNG；mixed 补丁为 blend over / dispose background / dispose previous，时长 `200,10,15,61000,0,200,...`，acTL plays=3（含 PNG CRC 重算） |
| `anim.avif` / `anim_gradient.avif` | ffmpeg `-f avif` 生成的 10 帧 AVIF（含 still 主图流 `v:0` + 动画轨 `v:1`）；gradient 用于隔离 YUV→RGB 边沿差异 |
| `still.avif` / `still_gradient.avif` | 静态 AVIF |
| `long.webp` / `long.apng` | 120x90×320 帧（50 ms）验证 300 帧截断 |
| `big_edge.webp` / `big_edge.apng` | 2400x1600×3 帧验证长边 2048 缩放 |
| `budget_anim.webp` | 1024x1024×70 帧（~28.6 ms）：旧版 280 MiB RGBA 预算需 0.75 步缩到 768x768；Rune 自身按 `w*h*16/3` 逐帧预算（~391 MiB）判定超 256 MiB 并退回单帧 |

## CLI

```powershell
$exe = ".\target\release\animated-formats.exe"
$media = "C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media"

& $exe --help
& $exe info "$media\anim_mixed.apng"
& $exe decode rune-codecs "$media\anim_mixed.webp"
& $exe decode rune-image "$media\budget_anim.webp"
& $exe decode av1oxide "$media\anim.avif" --iters 10
& $exe static webp-ffi "$media\still_alpha.webp" --out "$media\still_alpha.png"
& $exe compare rune-codecs ffmpeg "$media\anim_mixed.apng"
& $exe compare image webp-ffi "$media\anim_lossy.webp"
```

`decode` 默认套用旧版限额（长边 2048、300 帧、256 MiB 缩步预算、时长归一化）；
`--native` 关闭限额与缩放，用于原生分辨率逐像素对拍。`compare` 默认 native，
打印每帧像素差、最大通道差、时长/循环信息。

后端名：`rune-image`、`rune-codecs`（rune-webp + rune-codecs 直接使用）、`image`、
`webp-ffi`（webp/libwebp）、`av1oxide`、`ffmpeg`。

## 自动化对拍

```powershell
cargo test --release --test verify -- --nocapture
# 或一键： .\scripts\run-all.ps1
```

`tests/verify.rs` 覆盖：

- 时长钳制（<20→100、20→20、60000→60000、>60000→60000）与限额公式；
- WebP 无损/有损/混合 disposal+blend+时长+loop、rune-webp 默认背景色坑；
- APNG 普通/混合 disposal+blend+时长+loop，以及 ffmpeg 对 0 ms APNG 帧的 66.67 ms 改写与修正；
- AVIF 动画（av1oxide）与 ffmpeg 的 YUV 平面逐采样对拍（bit-exact）及 RGB 转换差异；
  Rune 拒绝 animated AVIF、静态 AVIF 经 WIC 可解；
- 300 帧截断、2048 长边、256 MiB 缩步与 Rune 预算回退行为；
- 静态 WebP（无损/带 alpha/有损）逐后端像素对拍。

素材目录不存在时测试打印 `SKIP` 并返回。

## 备注

- `cargo check --features image-avif-native` 在本机会失败：`image` 的
  `avif-native` 依赖 `dav1d 0.11.0 -> dav1d-sys 0.8.3`，其 build script 需要
  `pkg-config` + 系统 `libdav1d >= 1.3.0`（缺失），回退源码构建需要
  `git clone` dav1d + `meson` + `ninja`（本机也没有）；且 `image` 的
  `AvifDecoder` 只实现 `ImageDecoder`（静态首帧），不支持动画。
- `webp` crate 0.3.1 实际解析到 `libwebp-sys 0.9.6`，其 vendored libwebp 为
  **1.3.1（2023-06-23）**；该版本早于 1.3.2 的 CVE-2023-4863 修复，不适合作为
  解析不可信文件的最终依赖。纯 Rust 的 `rune-webp` / `image-webp` 不存在该问题。
