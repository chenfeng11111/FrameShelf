# Spike：WebP / APNG / AVIF 动图解码（`animated-formats`）

- 目录：`spikes/animated-formats/`（独立 Cargo workspace，edition 2024，不进根 workspace）
- 日期：2026-12-19；环境：Windows x64 MSVC，rustc/cargo 1.100.1，ffmpeg/ffprobe 9.1 full build，Rune 固定 revision `60cc4d6173295bc40ed772d48fe60587ee4b1669`
- 测试素材：全部生成在 `C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media\`（生成器 `src/bin/make_assets.rs`，**未放进仓库**）
- 依赖：`rune-image` / `rune-webp` / `rune-codecs`（固定 Rune revision）、`image = "=0.25.10"`（`webp`+`png`）、`png = "=0.18.1"`、`webp = "=0.3.1"`（实际解析到 `libwebp-sys 0.9.6`）、`av1oxide = "=0.6.2"`

## 0. 结论摘要

| 格式 | 推荐方案 | 结论 |
| --- | --- | --- |
| WebP 静态 / 动图（无损/有损、alpha、disposal/blend） | **`image` crate（`image-webp 0.2.5`）**；或 Rune 第一方 `rune-webp`（不新增第三方依赖） | **可行**。`image-webp` 与 libwebp 在有损静态/动图（无 blend）上逐像素一致；动图 OVER 混合与 libwebp/ffmpeg 仅差 ±1 LSB；`rune-webp` 无损与 libwebp/ffmpeg 逐像素一致，混合 ±1~2，但有损 WebP 的 YUV 上采样与 libwebp 差异较大（最大 191），更接近 ffmpeg 原生解码（≤3） |
| APNG | **`image` crate（`png 0.18.1`）**；或 `rune-codecs` 直接使用 | **可行**。不透明/无 blend 帧与 ffmpeg 逐像素一致；半透明 OVER 混合各家舍入相差 ±1 LSB（`image` 的 alpha 偶有 191 vs 192）。`image` 不支持 16-bit APNG；`rune-codecs` 源码支持 16-bit |
| AVIF 静态 / 动图 | **`av1oxide 0.6.2`（纯 Rust，原生动画 AVIS）**；`ffmpeg` 子进程作兜底/参考 | **可行（有色彩转换差异待决策）**。`av1oxide` 解出的 YUV 平面与 ffmpeg 逐采样**完全一致（0 差异）**；RGB 输出在锐利色边（testsrc2）上与 ffmpeg 最大差 154~195（4:2:0 色度上采样与 YUV→RGB 约定不同），平滑渐变最大差 5。Rune 明确拒绝 animated AVIF；`image` 的 `avif-native` 本机无法构建且只支持静态首帧 |

**不推荐**：

- **`rune-image` 高层 `ImageCache`/`Image` API 作为动图解码管线**：能解码 WebP/APNG（含动图），但 `frame_rgba` 经 8-bit 线性预乘 mip 往返，半透明像素产生 ±1~2 误差；不暴露循环次数与每帧 rect/blend/dispose；自身按 `w*h*16/3` 每帧（含 mip）做 256 MiB eager 预算，超预算时**直接退回单帧**而不是像旧版一样缩步适配（`budget_anim.webp`：旧版/Rune 底层 70 帧缩到 768×768，`rune-image` 只返回 1 帧且峰值仍达 278 MiB）。它适合作为 Rune 应用内 UI 图片播放层，但不适合作为严格兼容旧版限额/像素语义的解码实现。
- **`webp` crate 0.3.1 / `libwebp-sys 0.9.6`**：功能正确，但 `AnimDecoder::decode()` 一次性解完全部帧（无法在 300 帧/内存预算处提前停止）；且 vendored libwebp 为 **1.3.1（2023-06-23）**，早于 1.3.2 对 CVE-2023-4863 的修复，不应作为不可信文件的最终依赖。若必须与 libwebp 逐像素一致，应改用新版 `libwebp-sys`（0.14.5 vendored libwebp 1.6.0，本次未测）并直接用 C API 流式解码。
- **`image` 的 `avif-native`**：依赖 `dav1d 0.11.0 -> dav1d-sys 0.8.3`，本机实测 `cargo check --features image-avif-native` 在 build script 失败（缺少 `pkg-config` 与系统 `libdav1d >= 1.3.0`；源码回退还需要 `git clone` dav1d + `meson` + `ninja`，本机都没有；本机 VS BuildTools 的 LLVM 目录只有 `clang-format`/`clang-tidy`，没有 `clang.exe`/`libclang`）。且 `image 0.25.10` 的 `AvifDecoder` 只实现 `ImageDecoder`（读 primary item 首帧），未实现 `AnimationDecoder`。

## 1. 格式 × 方案矩阵

图例：✅ 可行且已逐像素/逐采样验证；🟡 可行但有需接受的差异或限制；❌ 不可行；⬜ 未验证。

| 格式 | 方案 | 结果 | 说明 |
| --- | --- | --- | --- |
| WebP 静态 | `rune-image` | 🟡 | 无损/有损可解；半透明无损图 `still_alpha.webp` 有 497/19200 像素差（最大 2，预乘 mip 往返）；不透明无损 0 差 |
| WebP 静态 | `rune-codecs`（`rune-webp`） | 🟡 | 无损/带 alpha 与 ffmpeg/libwebp 逐像素一致（0 差）；有损与 ffmpeg 差 ≤3（18180/19200 像素有差），与 libwebp 最大差 191（色度上采样不同） |
| WebP 静态 | `image`（`image-webp`） | 🟡 | 无损/带 alpha 0 差；有损与 libwebp 逐像素一致（0 差），与 ffmpeg 原生解码最大差 154（转换约定不同） |
| WebP 静态 | `webp`/libwebp FFI | 🟡 | 与 `image-webp` 完全一致；许可证/版本/CVE 风险见 §6 |
| WebP 静态 | `ffmpeg` 子进程 | 🟡 | 可解（自身参考），约 60 ms/次（小图） |
| WebP 动图（无损/混合 disposal+blend） | `rune-image` | 🟡 | 帧数/时长正确；像素最大差 1~2（预乘往返），循环次数 Unknown |
| WebP 动图 | `rune-codecs`（`rune-webp`） | ✅/🟡 | 无损且无 blend 0 差；混合 OVER 差 19520/192000、最大 2；无混合帧（残留混合像素外）一致；需把 ANIM 背景色覆盖为透明（否则 dispose-background 差 127） |
| WebP 动图 | `image`（`image-webp`） | ✅/🟡 | 无损无 blend 0 差；混合差 17952/192000、最大 1（alpha 偶有 191 vs 192）；不暴露背景色 setter（固定透明，符合 libwebp） |
| WebP 动图 | `webp`/libwebp FFI | ✅ | 与 ffmpeg 在无损/混合 asset 上完全一致（0 差）；失败点：一次全解、libwebp 1.3.1、不能提前截断 |
| WebP 动图 | `ffmpeg` 子进程 | ✅/🟡 | 帧数/时长/disposal/blend 正确；无 loop 信息；有损 WebP 走 ffmpeg 原生解码，与 libwebp 有转换差异；APNG/WebP 每次约 80~90 ms |
| APNG | `rune-image` | 🟡 | 可解；半透明像素最大差 1~2；循环 Unknown；不透明/无混合帧经预乘也会差 ±1 |
| APNG | `rune-codecs`（`rune-codecs::png`） | ✅/🟡 | Source 帧与 ffmpeg 0 差；混合 OVER 差 12126/192000、最大 1；16-bit APNG 源码支持（未实测）；需手写 APNG 合成状态机 |
| APNG | `image`（`png 0.18.1`） | ✅/🟡 | Source 帧 0 差；混合 OVER 差 12320/192000、最大 1（128 over 128 得 alpha=191，ffmpeg=192）；16-bit APNG 返回不支持错误（源码 `animatable_color_type`），未实测 |
| APNG | `webp`/`ffmpeg` | ✅/🟡 | `webp` 不支持；ffmpeg 像素正确但 **ffprobe 把 0/1 延迟改写成 66.67 ms**，需直接解析 `fcTL` 才与旧版归一化一致（本 spike 已修正） |
| AVIF 静态 | `rune-image`（`avif` feature，非默认） | 🟡 | 本机经 Windows WIC（已安装 `Microsoft.AV1VideoExtension`/`Microsoft.HEIFImageExtension`）可解；testsrc2 与 ffmpeg 最大差 226；`gbrp` 渐变图与 ffmpeg 0 差；首次冷启动 ~100 ms；无 dav1d.dll/heif.dll 时依赖系统扩展 |
| AVIF 静态 | `av1oxide` | 🟡 | 可解、快（~1.3 ms）；YUV 平面 bit-exact；testsrc2 RGB 与 ffmpeg 最大差 154，渐变 RGB 图 0 差 |
| AVIF 静态 | `image`（`avif-native`） | ❌ | 本机构建失败（缺 pkg-config/libdav1d/meson/ninja）；且只支持静态首帧 |
| AVIF 静态 | `ffmpeg` 子进程 | 🟡 | 可解，~60 ms/次 |
| AVIF 动图 | `rune-image` | ❌ | 明确报错：`AVIF: animated AVIF is not supported` |
| AVIF 动图 | `av1oxide` | ✅/🟡 | `.avis` 动画轨可解；帧数 10、时长 200 ms、循环 Infinite；YUV 平面与 ffmpeg **0 差异**；RGB 最大差 195（testsrc2 边缘）/5（yuv420p 渐变）；alpha 未验证 |
| AVIF 动图 | `image`（`avif-native`） | ❌ | 构建失败 + 无 `AnimationDecoder` |
| AVIF 动图 | `ffmpeg` 子进程 | ✅/🟡 | 可解；**必须选动画轨**（ffmpeg 的 `avif` muxer 输出 still 主图轨 `v:0` + 动画轨 `v:1`，默认 `-i` 只取到 1 帧）；~88 ms/次；无 loop 信息 |
| AVIF 动图 | `avif-rs` / `libavif` / `jc-libavif-sys` | ⬜ | `avif-rs` 需 build-time 下载 prebuilt 静态库且用 bindgen（本机无 `libclang`），并且其包装只解单帧；`libavif-sys` 需 CMake/网络；均未验证 |

## 2. 各方案详情

### 2.1 Rune 自带图像能力（固定 revision）

#### 2.1.1 `rune-image` 高层 API（`rune::image`）

- **能力来源**：`rune-image` 的 `webp` feature 用第一方 `rune-webp`（纯 Rust，VP8/VP8L/VP8X/ALPH/ANIM/ANMF，零依赖）；`png` feature 用第一方 `rune-codecs`（PNG/APNG，纯 Rust，基于 `rune-deflate`）；`gif` 类似。默认 features 确实包含 `webp`/`gif`/`png`/`jpeg`；`avif` **不在默认 features**（需显式开启，本次 spike 开启了 `avif` 以测试）。
- **API**：
  - `ImageCache::new(Arc::new(|| {}))`（Waker 仅用于通知；headless 进程无 Rune Runtime 也能工作）；
  - `cache.load(Arc<[u8]>)` / `load_with_limits(bytes, ImageLimits)` 返回 `Image`，解码在 Rune 的 decode worker 线程执行；
  - `image.wait() -> Result<[u32;2], &ImageError>` 阻塞调用线程直到完成；
  - `image.is_animated()`、`frame_count()`、`frame_ends() -> Option<&[f64]>`（累计结束秒数）、`duration()`；
  - `image.frame_rgba(i) -> Option<FrameRgba { width, height, rgba, gamut }>` 返回直通 alpha RGBA8；`to_rgba()` 只返回 frame 0；
  - `ImageLimits`：`with_max_side/max_pixels/max_alloc`（只能调低，上限 8192 / 8192² / 256 MiB）、`with_first_frame_only`、`with_stream_animations_over(threshold)`、`with_mips(false)` 等。
- **线程/headless**：无窗口/无 Runtime 可运行（本 spike CLI 就是普通 `main`）；文档要求 `wait()`/`frame_rgba()` 放在后台线程，不要阻塞 UI 线程；`ImageCache::new` 会 `mark_image_upload()`/`mark_image()`，否则 `Image::to_rgba()` 返回 `None`。`frame_rgba` 对 streamed 动画会按需同步解码，同样应在后台线程调用。
- **取到的 RGBA 精度坑**：`rune-image` 内部把每帧转成**线性光预乘 8-bit mip0**（sRGB 编码），`frame_rgba` 再从预乘缓冲反算直通 alpha。官方文档给出：不透明像素（α=255）精确往返；半透明像素 α≥128 最坏通道误差 ±1、α≥32 ±4、α=1 最多 55；α=0 的 RGB 归零。实测：
  - `anim_lossless.webp` / `anim.apng`（左 80 列 α=128）：9056/192000 像素与 ffmpeg 不同，**最大差 1**（如 `[62,17,0,128]` vs `[62,16,0,128]`）；
  - `still_alpha.webp`：497/19200 像素差，最大 2；
  - 不透明图（`still_lossless.webp`）0 差；
  - 混合 disposal/blend 图最大差 2（`anim_mixed.apng`：20024/192000）。
- **时长**：`frame_ends()` 是累计秒数，Rune 内部在 `scan::frame_duration_secs` 中对 `<=10 ms` 先改成 100 ms（浏览器规则），不是旧版 `<20 ms -> 100`。因为 `<=10 ms` 本来也 `<20 ms`，外层再套旧版归一化后结果一致；但取不到 0~10 ms 的「原始」时长（本 spike 记录到 `rune-image` 对 `anim_mixed.apng` 的 raw 为 `[200,100,15,61000,100,...]`，normalized 仍为 `[200,100,100,60000,100,...]`）。`>60000 ms` Rune 不截断，由外层截到 60000。
- **循环次数**：`Image` 公开 API **不暴露** loop count（`EagerMotion.plays` 为私有）；只能靠外层扫容器头（本 spike 记录 raw header hint，`loop_info=Unknown`）。
- **详情缺失**：不暴露每帧 rect/blend/dispose/required_frame（无法复刻旧版逐帧诊断或自定义合成策略）。
- **限额策略不匹配**（关键）：
  - Rune eager 动画预算是 `frames * (w*h*16/3)`（含 mip 链）`<= min(256 MiB, max_alloc)`；超出时**回退成首帧 still**（`motion=None`），不是旧版的「按 0.75 步缩放到 256 MiB RGBA 预算内」。
  - 实测 `budget_anim.webp`（1024×1024×70 帧，约 28.6 ms/帧）：旧版 RGBA 预算 280 MiB > 256 MiB → 1 步缩到 768×768（157.5 MiB，70 帧）；Rune 的 mip 预算 ≈ 391 MiB > 256 MiB → `frame_count()==1`、`is_animated()==false`，仅输出 1 帧、cycle=100 ms，但进程峰值工作集仍达 **278.0 MiB**（远高于底层实现同一文件的 180.5 MiB）。
  - `load_scaled` 对动图只解 frame 0（文档明确），不能用于动图播放；`with_stream_animations_over` 是「保留 frame0+编码字节+最多两帧解码缓存 + 后台线程」的流式播放模式（本次未实测），不是产出全部帧的限额策略。
  - `load_scaled_with_limits` 走的是 `ImageLimits` 的 `max_side/max_pixels` 上限（直接拒绝而不是缩放）。
  - 对不触发 Rune eager 预算的资产（`long.webp` 320 帧 120×90、`big_edge.webp` 2400×1600×3 帧），Rune 会保留全部帧；本 spike 外层仍能截前 300 帧 / 长边缩到 2048（`long.*` 300 帧 12.36 MiB；`big_edge.*` 2048×1365 31.99 MiB，但 `rune-image` 已把 2400×1600 全尺寸帧与 2 倍 mip 驻留内存，峰值 114 MiB vs 底层 75~90 MiB）。
- **AVIF**：开启 `avif` feature 后，静态 AVIF 走 `dav1d.dll -> heif.dll -> WIC`（Windows Runtime 动态加载）；本机没有 `dav1d.dll`/`heif.dll`，实际由 **WIC + 已安装的 AV1/HEIF 系统扩展**解出（首次冷启动 ~100 ms，热 ~6 ms）；animated AVIF（`avis`）在预检阶段被明确拒绝：`AVIF: animated AVIF is not supported`。

#### 2.1.2 直接使用 Rune 第一方 codec crates（`rune-webp` + `rune-codecs`）

- `rune_webp::AnimDecoder::new(bytes, DecodeLimits)` + `next_composited(AlphaMode::Straight)` 直接产出全画布直通 RGBA8 + `duration_ms`，内部做 RFC 9649 dispose/blend；`decode_rgba8` 解静态图；`decode_info` 取 `is_animated/num_frames/loop_count/background_color`。
- `rune_codecs::png::ApngDecoder::new(bytes, limits)` / `OwnedApngDecoder` + `next_frame(AlphaMode::Straight)` 产出**子矩形** RGBA8 + `FrameControl { width,height,x_offset,y_offset,delay_num,delay_den,dispose_op,blend_op }`，需要自己实现 APNG 合成状态机（本 spike `backends/rune_codecs.rs` 复刻了 Rune `ApngFrames` 的 `current/previous` 状态机与 f32 Porter-Duff OVER）。
- **优势**：纯 Rust、零额外第三方依赖（都在 Rune 仓库，MIT）、比 `rune-image` 小得多（探针二进制 357.5 KiB vs 1,164.5 KiB）、可逐帧流式读取并在 300 帧处直接停、直通 alpha 无预乘往返误差、暴露 loop count / APNG 控制字段；`rune-webp` 有 `DecodeLimits`（默认 8192 边长/8192² 像素/256 MiB，可收紧）并在分配前校验。
- **实测**：无损 WebP 与 APNG（Source 帧）与 ffmpeg **逐像素完全一致**；混合 OVER 帧差 ±1~2（见 §3）；有损 WebP 与 ffmpeg 原生解码最大差 3，但与 libwebp 最大差 191（`rune-webp` 的 YUV 上采样/转换更接近 ffmpeg 原生而不是 libwebp）。
- **背景色坑**：`rune_webp::AnimDecoder` 默认用文件 `ANIM` 背景色清画布/清 dispose-background 矩形。ffmpeg `libwebp_anim` 编码出的文件 `ANIM` 背景是 `0xffffffff`（不透明白），而 libwebp/ffmpeg/Rune-image/image-webp 都按透明清空。在 `anim_mixed_bgwhite.webp` 上不覆盖背景色时，frame 4 与 ffmpeg 最大差 **127**；调用 `decoder.set_background_color([0,0,0,0])` 后恢复为 ±1~2（仅混合舍入）。生产必须覆盖为透明以匹配浏览器/libwebp/Rune-image 行为。

### 2.2 `image` crate 0.25.10

- 依赖配置：`image = { version = "=0.25.10", default-features = false, features = ["webp", "png", "rayon"] }`；解析到 `image-webp 0.2.5`、`png 0.18.1`（共享给 CLI 写 PNG）。
- **WebP**：`image::codecs::webp::WebPDecoder::new(Cursor)`；`AnimationDecoder::loop_count() -> LoopCount::{Infinite, Finite(NonZeroU32)}`；`into_frames()` 惰性逐帧产出 `Frame`（`delay().numer_denom_ms()`，`into_buffer() -> RgbaImage` 直通 alpha）。`WebPDecoder` 本身不暴露总帧数与 `is_animated`，本 spike 扫 RIFF 头取 `ANMF` 个数（`webp_header`）；生产可直接数或依赖 `image-webp`。
- **APNG**：`image::codecs::png::PngDecoder::new(Cursor)` -> `is_apng()` -> `apng()` -> `loop_count()`/`into_frames()`；帧同样是惰性产出全画布合成后的 `RgbaImage`。总帧数/plays 本 spike 扫 `acTL` 取得（`apng_header`）。**16-bit APNG**：`animatable_color_type` 在 `ApngDecoder::new` 里返回不支持错误（源码里另有一处 `unreachable!("16-bit apng not yet support")`，因前置检查不会到达）；本次未生成 16-bit APNG 实测。
- **WebP 背景色**：`image-webp` 的 `background_color` 默认 `None`（清透明），`set_background_color` 存在但 `image` 的 `WebPDecoder` 包装不转发，因此总是清透明，与 libwebp/Rune-image 一致。
- **精度**：
  - 无损 WebP（含 alpha）与 libwebp/ffmpeg 逐像素一致；有损 WebP（静态与无 blend 动画）与 libwebp 逐像素一致（`image vs webp-ffi` 差异 0），与 ffmpeg 原生解码差异大（静态 max 154、动画 max 192，色度上采样/转换不同）；
  - 动图 OVER 混合：与 libwebp/ffmpeg 差 17952/192000、最大 1（`image-webp` 的 `do_alpha_blending` 与 libwebp 整数近似混合差 1 LSB）；
  - APNG OVER 混合：与 ffmpeg 差 12320/192000、最大 1（`Rgba::blend` 在 128 over 128 得 alpha=191，ffmpeg 为 192）。
- **限额策略**：惰性迭代器非常容易实现 300 帧截断、按 `kept` 计算 256 MiB 目标尺寸并逐帧缩放/丢弃原图；`image` 的 `Limits` 只能限制单帧分配，动画总预算需外层控制（本 spike 已完成）。
- **AVIF**：
  - `image` 默认 `avif` feature 只包含**编码器** `ravif`（本 spike 未启用 default features）；
  - `avif-native` 解码 feature = `mp4parse 0.17 + dav1d 0.11.0`（`dav1d-sys 0.8.3`）。实测 `cargo check --features image-avif-native` 失败：
    ```text
    thread 'main' panicked at ...\dav1d-sys-0.8.3\build.rs:82:10:
    called `Result::unwrap()` on an `Err` value: PkgConfig(Could not run
    `PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1 pkg-config --libs --cflags dav1d 'dav1d >= 1.3.0'`
    The pkg-config command could not be found. ...)
    ```
    `dav1d-sys` 的源码回退需要 `git clone` dav1d + `meson` + `ninja`（本机无）；即使装上 libdav1d，`image` 的 `AvifDecoder` 也只实现 `ImageDecoder::read_image`（primary item 首帧），**没有 `AnimationDecoder`**，不覆盖动图。

### 2.3 ffmpeg / ffprobe 子进程兜底

- 实现（`backends/ffmpeg.rs`）：
  1. `ffprobe -v error -select_streams v -show_entries stream=index,codec_name,width,height,nb_frames,avg_frame_rate -of default=nw=1` 找视频流；多视频流时优先 `nb_frames > 1` 的流（AVIF 动画轨）；
  2. `ffprobe ... -select_streams v:<ord> -show_entries frame=best_effort_timestamp_time,duration_time -of default=nw=1` 取每帧时长；
  3. `ffmpeg -v error -nostdin -i FILE -map 0:<stream_index> -fps_mode passthrough -pix_fmt rgba -f rawvideo pipe:1` 取直通 alpha RGBA8 原始帧（按 `w*h*4` 切帧）；
  4. APNG 额外直接解析 PNG `fcTL` 的 `delay_num/delay_den` 覆盖 ffprobe 时长（见下）。
- **可行性**：三个格式都能解码（静态与动图）；像素与 disposal 合成由 ffmpeg 解码器完成，`anim.apng`/`anim_lossless.webp` 与各纯 Rust 解码器一致；`anim_mixed.apng` 与 `rune-codecs`/`image` 仅差混合舍入 ±1；`anim_mixed.webp` 与 libwebp 逐像素一致（0 差）。
- **帧时序准确性坑**：
  - WebP：ffprobe `duration_time` 与 ANMF 时长一致（补丁 asset：`200,10,60001,15,0,200,...` 秒→ms）；
  - **APNG**：ffmpeg 的 APNG demuxer 会把 `delay_num=0`（0 ms）改写成约 **66.67 ms（1/15 s）**（`ffprobe -show_packets` 也是 `0.066670`），而 `fcTL` 原始值是 0；如直接用 ffprobe 时长，旧版归一化会得 67 ms 而不是 100 ms。本 spike 的 ffmpeg 后端对 PNG 文件直接解析 `fcTL` 并用 `apng_frame_delays_ms()` 覆盖，输出与其它后端一致；notes 中会记录 `ffprobe reported 66.670 ms for a 0 ms fcTL delay; using raw fcTL delays parsed from PNG`。
  - **AVIF**：ffmpeg 用 `avif` muxer 编码多帧输入时会写出两个视频流：`v:0` 为 still primary item（`nb_frames=1`），`v:1` 为动画轨（`nb_frames=10`、`avg_frame_rate=5/1`、duration=2.0s）。**默认 `ffmpeg -i anim.avif -f rawvideo` 只输出 1 帧**（选中 `v:0`）；必须按 `nb_frames>1` 选择动画轨（或 `-map 0:v:1`）。本 spike 的 ffprobe 选择逻辑已处理；`anim.avif` 提取 10 帧、每帧 200 ms。
- **循环次数**：ffprobe 不暴露 WebP ANIM loop / APNG plays / AVIF repetition，需自己扫容器（本 spike 的 ffmpeg 后端标 `Unknown`）。
- **耗时/内存**：
  - 每次解码要起 ffprobe + ffmpeg 两个子进程：小图 10 帧总墙钟约 **78~95 ms**（进程内热身后 `bench` 值：WebP 81.5 ms、APNG 80.2 ms、AVIF 88.0 ms）；其中 `ffmpeg` 解码进程本身约 31~36 ms（notes 中 `ffmpeg_decode_process_ms`），其余是进程启动/ffprobe。
  - 子进程采样峰值工作集（PowerShell 轮询）：`anim.avif` 10 帧 33.2 MiB（76 ms）、`big_edge.webp` 2400×1600×3 帧 114.2 MiB（248 ms，输出 rawvideo 46 MB）、`budget_anim.webp` 1024×1024×70 帧 50.4 MiB（690 ms，输出 rawvideo 280 MB）。
  - 本 spike 的 ffmpeg 后端用 `Command::output()` 把整个 rawvideo 读入内存再切帧；对 `budget_anim.webp` 会额外占 ~280 MiB。生产若用 ffmpeg，必须改为流式读 stdout、逐帧合成/缩放并丢弃，或直接输出到管道由消费方限速；同时要加超时/取消/进程清理。
- **许可证**：ffmpeg 是外部可执行文件，调用方不链接其库；本机 gyan.dev 9.1 full build 配置含 `--enable-gpl --enable-version3`（**GPLv3**）。分发需按 GPLv3 提供对应源码/许可（项目已计划随 libmpv 处理 FFmpeg 合规；若想降低义务需换 LGPL 构建的 ffmpeg，但 `libwebp`/libx264 等编码器取决于构建选项）。

### 2.4 其他方案

#### 2.4.1 `webp` crate 0.3.1 / `libwebp-sys`（libwebp FFI）

- 实际依赖解析：`webp 0.3.1` -> `libwebp-sys 0.9.6`（Cargo.toml 写 `^0.9.3`），其 `vendor/` 是 libwebp **1.3.1**（`vendor/NEWS`: `6/23/2023: version 1.3.1`；decoder ABI `0x0209`）；用 `cc` 在 MSVC 下编译 C 源码（本机 VS 2022 BuildTools 可用，编译成功）。
- 用法：静态 `webp::Decoder::new(&bytes).decode() -> Option<WebPImage>`（有 alpha 返回 RGBA，否则 RGB 需补 alpha=255）；动图 `webp::AnimDecoder::new(&bytes).decode() -> DecodeAnimImage`，`get_frame(i)` 提供 `get_image()`/`get_time_ms()`/`layout()`/`width()`/`height()`，`loop_count`/`bg_color` 来自 `WebPAnimInfo`。时间戳是累计结束时间（libwebp `anim_decode.c`: `timestamp = prev_frame_timestamp_ + iter.duration`），差分即每帧时长（实测 `[200,10,60001,15,0,...]`）。
- 结果：无损/混合 WebP 与 ffmpeg 逐像素一致；有损与 `image-webp` 完全一致、与 ffmpeg 原生最大差 154/192；WebP 背景透明清空（libwebp 在 `prev_frame_disposed_` 上 `ZeroFillFrameRect`，`ANIM` bgcolor 只存入 `info_.bgcolor` 不参与清除）。
- 问题：
  1. `webp` crate 的 `AnimDecoder::decode()` 在 libwebp 内部一次解码**全部帧**并复制到 `Vec<DecodeAnimFrame>`；无法在 300 帧/256 MiB 处提前停，内存峰值不受旧版限额控制；
  2. vendored **libwebp 1.3.1** 早于 1.3.2 的 CVE-2023-4863（VP8L 堆溢出）修复，不适合解析不可信文件；
  3. `libwebp-sys 0.14.5`（crates.io 最新，vendored libwebp **1.6.0**）有预生成 `WebPAnimDecoder*` FFI 可直接流式调 `WebPAnimDecoderGetNext`，但本次未构建/未测试；若需要 libwebp 逐像素一致性，应优先评估它而不是 `webp 0.3.1`。
- 许可证：`webp` crate `MIT OR Apache-2.0`；`libwebp-sys` 绑定 `MIT`；vendored libwebp `BSD-3-Clause`（`vendor/COPYING`，Google）+ 附加专利授权（`vendor/PATENTS`）；`libwebp-sys 0.14.5` 同为绑定 MIT + libwebp 1.6.0 BSD-3-Clause（未构建，vendored 目录无 configure.ac，版本见 `vendor/README.md` 的 `v1.6.0`）。

#### 2.4.2 `av1oxide 0.6.2`（纯 Rust AVIF/AVIS）

- 定位：`#![forbid(unsafe_code)]` 的稳定 Rust 重实现（对标 dav1d 1.5.5），内置 `.avif`/`.avis` 容器、单图/grid/alpha/`clap`/`irot`/`imir`、流式动画 `AvifSequenceDecoder`（`next_frame()` / `nth_frame()` 随机访问）、`AvifSequenceInfo { width,height,frame_count,timescale,duration_sec,repetition_count,has_alpha,... }`、`AvifFrame { image, pts_sec, duration_sec, is_keyframe }`。
- 用法：静态 `av1oxide::avif::decode_rgba8(&bytes) -> RgbaImage { width,height,pixels }`（直通 RGBA8）；动图 `parse_sequence_info(&bytes)` 取维度/帧数/循环/时间基，`AvifSequenceDecoder::new(&bytes)` + `next_frame()` + `frame.image.to_rgba8()`；`AvifDecodeConfig` 可设 `allocation_limit` 等预算（本 spike 用默认）。
- 实测（`anim.avif`，10 帧 160×120，200 ms）：
  - 帧数 10、raw/normalized 时长全部 200 ms、`loop_info=Infinite`（`repetition_count=Infinite`，timescale=10240，duration_sec=2.000）；
  - **YUV 平面与 ffmpeg 参考逐采样完全一致**（`tests/verify.rs::avif_yuv_planes_match_ffmpeg_reference` 输出 `differing_samples=0 max_delta=0`，Y/U/V 共 10 帧×28,800 采样）；
  - RGB 输出与 ffmpeg 比较：`anim.avif`(testsrc2 yuv420p) 179212/192000 像素不同、最大差 195；`anim_gradient.avif`（平滑 yuv420p）最大差 5；`still_gradient.avif`（`gbrp` 全范围 Identity，nclx matrix=0）0 差。差异来自 YUV→RGB 矩阵/范围/4:2:0 色度上采样实现不同，不是 AV1 码流解码错误；
  - `still.avif` 静态 1.1~1.4 ms（热）vs ffmpeg 60 ms；`anim.avif` 10 帧热 5.4 ms（`anim_gradient.avif` 2.8 ms）vs ffmpeg 86~88 ms；本进程峰值工作集 12.7 MiB（小图 CLI）。
  - 体积代价大：探针二进制 **10,854 KiB（10.6 MiB）**（全 spike 合并后 13.1 MiB）。
- 循环：`LoopCount::{Infinite, Count(n)}`，其文档明确 `Count(n)` 是「额外重复次数，0=播一次」，本 spike 映射为 `Plays(n+1)`。
- 未验证：alpha（ffmpeg 的 avif muxer 实测不保留 alpha：`yuva420p` 输入生成的 `anim_alpha.avif` 解出 alpha 全 255、pix_fmt 为 yuv420p）、10/12-bit/HDR/ICC/gain map、非 ffmpeg 编码器生成的 AVIS 文件、不规则帧时长/非零循环次数。
- 许可证：`BSD-2-Clause`（`LICENSE` 含 VideoLAN/dav1d 版权与两条款 BSD 文本）。传递依赖（其 README 列出）：`bytemuck` (Zlib OR Apache-2.0 OR MIT)、`crossbeam-utils` / `parking_lot` / `rayon-core` / `indexmap` (MIT OR Apache-2.0 / Apache-2.0 OR MIT)、`memchr` (Unlicense OR MIT)、`rustc-hash` (Apache-2.0 OR MIT)、`libm` (MIT)、`flate2` (MIT OR Apache-2.0，zlib-rs)。`dav1d` 本身是 BSD-2-Clause；`av1oxide` 是其纯 Rust 重实现，不是链接 libdav1d。

#### 2.4.3 其他未走通的 AVIF 方案

- `image` 的 `avif-native`：见 §2.2，本机构建失败且只支持静态首帧。
- Rune `rune-image` 的 `avif`：静态可走系统 WIC（本机可用），动画被拒绝；不满足动图需求。
- `avif-rs 26.10.3`（Apache-2.0，下载预编译 libavif+SVT-AV1+dav1d 静态库，bindgen 生成绑定）：本机无 `libclang`（VS BuildTools 的 Llvm 目录只有 clang-format/tidy），build 脚本还会从 GitHub Release 下载 bundle（需要镜像或 `AVIF_BINARIES_DIR`）；且其 `AvifDecoder` 只调用一次 `avifDecoderNextImage`，无动画迭代 API。未实测。
- `libavif` / `libavif-sys` / `jc-libavif-sys`：需要 CMake 构建 libavif（及依赖源码下载）或预编译归档；未实测。`jc-libavif-sys` 有 prebuilt-first 与源码回退，但许可证/下载/维护状态需另行核对。

## 3. 行为验证结果（帧数 / 时长 / disposal / blend / 像素对拍）

### 3.1 测试素材设计

- `anim_lossless.webp` / `anim_lossy.webp`：ffmpeg `libwebp_anim` 生成 10 帧 160×120、200 ms、左 80 列 α=128；子矩形帧、`blend=none`、`dispose=none`。
- `anim_mixed.webp`：由无损文件补丁（Rust `make_assets`）：帧 1 `blend=over`，帧 2 `dispose=background + blend=over`，帧 3 `dispose=background + overwrite`，帧 4 `blend=over`，时长 `200,10,60001,15,0,200×5`，ANIM loop=2，背景透明。
- `anim.apng`：ffmpeg apng 生成 10 帧，相同 alpha 布局；子矩形、`blend=Source`、`dispose=None`。
- `anim_mixed.apng`：补丁并重算 PNG CRC：帧 1 `blend=Over` + 10 ms，帧 2 `dispose=Background` + 15 ms，帧 3 `dispose=Previous + blend=Over` + 61000 ms，帧 4 0 ms，acTL `num_plays=3`。
- `anim.avif`：ffmpeg `libaom-av1` 生成 10 帧 160×120@5fps，含 still 主图流 `v:0` + 动画轨 `v:1`；`still.avif`/`anim_gradient.avif` 等见 §0。
- `anim_mixed_bgwhite.webp`：与 mixed 相同，但 `ANIM` 背景保留 ffmpeg 编码器写的 `0xffffffff`。

### 3.2 帧时长（ms）

| 文件 | 后端 | raw | normalized（旧版规则） |
| --- | --- | --- | --- |
| `anim_mixed.webp` | `rune-codecs` / `image` / `webp-ffi` / `ffmpeg` | `[200,10,60001,15,0,200,200,200,200,200]` | `[200,100,60000,100,100,200,200,200,200,200]` |
| `anim_mixed.webp` | `rune-image` | `[200,100,60001,15,100,200,...]`（Rune 先把 ≤10ms 改成 100） | 同上 |
| `anim_mixed.apng` | `rune-codecs` / `image` / 修正后 `ffmpeg` | `[200,10,15,61000,0,200,...]` | `[200,100,100,60000,100,200,200,200,200,200]` |
| `anim_mixed.apng` | 未修正的 ffprobe | 第 5 帧 `66.67` | 会错误得到 `67`（因此后端解析 `fcTL` 修正） |
| `anim_mixed.webp` 循环 | rune-codecs / image / webp-ffi | ANIM loop=2 → `Plays(2)` | `rune-image`/`ffmpeg` 不暴露（Unknown；raw header hint=2） |
| `anim_mixed.apng` 循环 | rune-codecs / image | acTL plays=3 → `Plays(3)` | `rune-image`/`ffmpeg` 不暴露（Unknown；raw header hint=3） |
| `anim.avif` | `av1oxide` | 10×200 | 10×200；`Infinite`；ffmpeg 不暴露循环 |

边界单测（`duration_normalization_rules`）：`0→100`、`10→100`、`19→100`、`20→20`、`200→200`、`60000→60000`、`61000→60000`。

> 循环语义备注：本 spike 仅记录各库暴露的原始字段与映射（WebP 非零 loop 透传为 `Plays(N)`；av1oxide 的 `Count(n)` 按文档是额外重复次数 → `Plays(n+1)`；APNG `num_plays` 为总播放次数；Rune-image/ffmpeg 不暴露）。GIF 的「额外重复」与 WebP/APNG/AVIF 的字段语义是否一致，Phase 1 接入时需按格式核对一次。

### 3.3 逐像素对拍（`compare`，native，透明像素 RGB 忽略，tolerance=0）

像素统计为 10 帧合计（192,000 像素），除静态为 19,200 像素：

| 文件 | 后端 vs ffmpeg | differing_pixels | max_channel_delta | 备注 |
| --- | --- | --- | --- | --- |
| `anim_lossless.webp` | `rune-codecs` / `image` / `webp-ffi` | 0 | 0 | 完全一致 |
| `anim_lossless.webp` | `rune-image` | 9,056 | 1 | 半透明 α=128 像素预乘往返 |
| `anim_mixed.webp` | `webp-ffi` | 0 | 0 | 与 ffmpeg 完全一致（含 blend/disposal） |
| `anim_mixed.webp` | `image` | 17,952 | 1 | OVER 混合舍入 ±1 |
| `anim_mixed.webp` | `rune-codecs` | 19,520 | 2 | OVER 混合舍入 ±1~2 |
| `anim_mixed.webp` | `rune-image` | 26,042 | 2 | 混合 + 预乘往返 |
| `anim_lossy.webp` | `rune-codecs` | 178,821 | 3 | 有损 VP8 纯 Rust 解码，接近 ffmpeg 原生 |
| `anim_lossy.webp` | `image` / `webp-ffi` | 182,264 | 192 | 二者彼此 0 差；与 ffmpeg 的差异来自 YUV 上采样/转换（testsrc2 锐利色边） |
| `anim_lossy.webp` | `rune-image` | 180,888 | 4 | 在 `rune-webp` 基础上再 +预乘往返 |
| `anim.apng` | `rune-codecs` / `image` | 0 | 0 | Source 帧完全一致 |
| `anim.apng` | `rune-image` | 9,056 | 1 | 半透明预乘往返 |
| `anim_mixed.apng` | `rune-codecs` | 12,126 | 1 | OVER 混合舍入；帧 0 0 差 |
| `anim_mixed.apng` | `image` | 12,320 | 1 | 128 over 128 得 alpha 191 vs 192 |
| `anim_mixed.apng` | `rune-image` | 20,024 | 2 | 混合 + 预乘往返 |
| `anim.avif` | `av1oxide` | 179,212 | 195 | YUV 平面 0 差（见 §3.4）；RGB 转换/色度上采样差异 |
| `anim_gradient.avif` | `av1oxide` | 188,600 | 5 | 平滑 yuv420p 渐变，转换舍入 |
| `still_lossless.webp` | 全部（除 ffmpeg 自己） | 0 | 0 | 含 `rune-image` |
| `still_alpha.webp` | `rune-codecs` / `image` / `webp-ffi` | 0 | 0 | 完全一致 |
| `still_alpha.webp` | `rune-image` | 497 | 2 | 半透明预乘往返 |
| `still_lossy.webp` | `rune-codecs` / `rune-image` | 18,180 | 3 | |
| `still_lossy.webp` | `image` / `webp-ffi` | 18,379 | 154 | 二者彼此 0 差 |
| `still.avif` | `av1oxide` | 18,928 | 154 | testsrc2 yuv420p |
| `still.avif` | `rune-image`（WIC） | 16,597 | 226 | 与 av1oxide 之间也有 9,393 像素/最大 152 差 |
| `still_gradient.avif` | `av1oxide` / `rune-image` | 0 | 0 | 该文件被 ffmpeg 编码成 `gbrp`（RGB Identity，全范围） |

`image` 与 `webp-ffi` 的有损解码完全一致（`compare image webp-ffi anim_lossy.webp`：0 差）；`rune-codecs` 与 `webp-ffi` 的有损差最大 191（`tests/verify.rs` 断言 >50 以记录该上采样族差异）。

### 3.4 AVIF YUV 平面 bit-exact 验证

`tests/verify.rs::avif_yuv_planes_match_ffmpeg_reference`：用 `ffmpeg -i anim.avif -map 0:v:1 -c:v rawvideo -pix_fmt yuv420p` 取 10 帧 YUV420p 参考，逐帧比较 `av1oxide` 的 `y_row_u8`/`u_row_u8`/`v_row_u8`：

```text
avif YUV plane comparison vs ffmpeg: differing_samples=0 max_delta=0
```

结论：`av1oxide` 的 AV1 解码 + 动画轨时间戳/顺序与 ffmpeg **逐采样一致**；RGB 差异全部来自 YUV→RGB 转换与 4:2:0 色度上采样/范围/矩阵约定（ffmpeg 的 AVIF 输出 `nclx` 为 primaries=2/transfer=2/matrix=2/全范围标志 0，即未指定色度矩阵但限幅范围；渐变或 Identity RGB 文件差异消失）。

### 3.5 disposal / blend 合成准确性

- WebP：libwebp（`webp-ffi`）与 ffmpeg 在 `anim_mixed.webp` 上完全一致，说明补丁资产确实触发 blend over 与 dispose background；`rune-webp`/`image-webp` 合成结果仅在半透明 OVER 舍入上差 ±1~2，disposal 区域清空/保留/覆盖语义一致（若有语义错误，diff 会是整块区域而非 480~18460 个边缘/混合像素）。
- Rune-webp 的 dispose-background 背景色差异（opaque white vs transparent）单独用 `anim_mixed_bgwhite.webp` 验证：默认 `AnimDecoder` 与 ffmpeg 最大差 127；覆盖透明后回到 ±1~2。
- APNG：`anim_mixed.apng` 同时含 `blend=Over`、`dispose=Background`、`dispose=Previous`；三套合成（rune-codecs 手写状态机、image `png`+`Rgba::blend`、ffmpeg）在 disposal 结构上一致（差异只有混合舍入 ±1，且所有非 blend 帧 0 差）；帧 0 为 Source 覆盖，四家（含 `rune-image` 除预乘外）一致。
- AVIF：ffmpeg 生成的动画轨为帧内编码 YUV420p，无逐帧 alpha/blend/disposal 矩形（AVIF 轨道是 MIAF 视频轨，不存在 GIF/WebP 式 disposal），因此 disposal/blend 项对 AVIF 不适用；alpha 动画未验证。

## 4. 直通 alpha RGBA8 与 Rune `Pixels::from_rgba` 衔接

- **输出格式**：本 spike 所有后端统一产出 `width*height*4` 的 **straight-alpha（非预乘）sRGB RGBA8**、行主序无 padding：
  - `rune-codecs`：`rune_webp::AnimDecoder::read_frame_into/next_composited(AlphaMode::Straight)`、`rune_codecs::png::ApngDecoder::next_frame(AlphaMode::Straight)`；
  - `image`：`WebPDecoder`/`ApngDecoder` 的 `Frame::into_buffer()` 为 `RgbaImage` 直通 alpha；
  - `webp-ffi`：`AnimDecoder` 用 `MODE_RGBA`（非预乘）`WebPDecodeRGBA`；
  - `av1oxide`：`to_rgba8()`（直通；若 `premultiplied_alpha` 标记为真时其内部处理本次未验证）；
  - `rune-image`：`Image::frame_rgba` 名义上返回直通 alpha，但**经过 8-bit 线性预乘 mip 往返**，半透明像素有 ±1~2（α 越小误差越大，文档最坏 55@α=1），α=0 的 RGB 被清零（diff 工具已忽略双方 α=0 的 RGB）；
  - `ffmpeg`：`-pix_fmt rgba -f rawvideo` 输出直通 alpha（`anim.apng`/`anim_lossless.webp` 与无损解码器 0 差可证）。
- **Rune `Pixels::from_rgba` 衔接注意点**（来自固定 revision 的 `crates/rune-image/src/pixels.rs` 与 `docs/RUNE_API_NOTES.md`）：
  1. `Pixels::from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Pixels` 期望**直通 alpha sRGB RGBA8**，长度必须严格等于 `width*height*4` 且非空，否则返回空 handle。本 spike 的 RGBA8 输出可直接传入；**不要传预乘缓冲**。
  2. `from_rgba` 会 move `Vec<u8>` 不拷贝；`from_shared(w,h,Arc<[u8]>)` 可零拷贝共享 `Arc<[u8]>`（多帧缓存/复用友好）。`from_rgba_gpu_only` 在 GPU 上传后释放 CPU 字节缓冲（需要 `on_reload` 重新提供像素，适合大动图/大量预览，但会增加重传逻辑）。
  3. 该 revision **没有 `Pixels::replace`**；播放动图时按帧创建新的 `Pixels`（`from_rgba`/`from_shared`/`from_rgba_gpu_only`）并更新 `Live<Pixels>`，或使用 `ImageCache` + `AnimationControl`（`Pixels::with_animation_control`）让 Rune 自己驱动帧选择；若走外部解码，用后台 `task::spawn` 解码/缩放/转 RGBA 后 `AppHandle::update` 上屏，切勿在 UI 线程做解码或大 `Vec` 拷贝。
  4. 预算口径：旧版 300 帧 / 256 MiB 只算解码后 RGBA 帧字节；`Pixels`/GPU 纹理/图集副本会再占一份内存。`from_rgba` / `from_shared` 至少避免额外 CPU 拷贝；若用 `from_rgba_gpu_only` 可释放 CPU 帧，但需要 reload 路径。生产应把 Pixels/纹理占用纳入全局预算（或降低 `max_edge`，旧版传面板尺寸而非固定 2048）。
  5. 颜色：本 spike 不做 ICC/EXIF（动图 WebP/APNG/AVIF 未处理 ICC/EXIF orientation；静态 WebP 不涉及方向；`rune-image` 的 `FrameRgba.gamut` 可能为 DisplayP3；`Pixels::from_rgba` 视为 sRGB，非 sRGB 需先在解码侧转 sRGB）。Rune-image 的 mip0 是线性预乘编码，`frame_rgba` 已做 unpremultiply；直接走 `rune-webp`/`rune-codecs`/`image` 则不存在这层误差。

## 5. 限额策略（300 帧 / 256 MiB / 长边 2048 / 时长钳制）实现评估

公式（本 spike `src/lib.rs`，与旧 `AnimatedImageLoader`/上一 spike 一致）：

1. 长边上限 `min(max_edge, 2048)`（`max_edge` 默认 2048），`scale = min(1, max_edge / max(w,h))`；
2. `kept = min(磁盘帧数, 300)`；循环只累计保留帧的时长；
3. `while scale > 0.02 && round(w*scale)*round(h*scale)*kept*4 > 256 MiB { scale *= 0.75; steps++ }`；到 0.02 仍超则标记 `budget_exceeded_after_min_scale=true`（旧版行为，不截帧）；
4. 时长 `raw < 20 ms -> 100 ms`，`>60000 ms -> 60000 ms`（先四舍五入到整 ms）；
5. 每帧解码后在预乘空间缩放（本 spike 用双线性，Skia 版生产可继续用 Skia 线性采样），再转直通 alpha、存入目标帧。

| 后端 | 300 帧截断 | 256 MiB 缩步 | 长边 2048 | 备注 |
| --- | --- | --- | --- | --- |
| `rune-codecs`（`rune-webp` + `rune-codecs`） | 容易（`AnimDecoder`/`ApngDecoder` 惰性逐帧，到 300 体面停止） | 容易（外层缩放后丢弃原帧；需按帧数预计算目标尺寸） | 容易 | 推荐；APNG 需自己维护状态机（本 spike 已实现） |
| `image`（`image-webp` + `png`） | 容易（`Frames` 迭代器惰性；帧数需扫 RIFF/acTL） | 容易 | 容易 | 推荐；`image` 的 `Limits` 只限单帧，需外层总预算 |
| `av1oxide` | 容易（`AvifSequenceInfo.frame_count` 已知，`next_frame` 逐个解，到 300 停） | 容易 | 容易 | 推荐 AVIF 方案 |
| `webp` crate（libwebp FFI） | **难**（`decode()` 一次解全部帧；需换 `libwebp-sys` 原始 `WebPAnimDecoderGetNext` 流式） | 同上，库已把全部帧解到内存 | 可外层缩放 | 不推荐当前 `webp` crate |
| `rune-image`（`ImageCache`） | 可（外层只取前 300，但 Rune 已解全部并驻留 mip） | **不匹配**：自身超预算直接回退单帧，无法按 0.75 缩步生成 70 帧；`ImageLimits` 只能收紧不能放大 | 需外层缩放（Rune 保留全尺寸帧+mip） | 不推荐作为解码/限额实现 |
| `ffmpeg` 子进程 | 可（限制读多少帧/只处理前 300 帧） | 可（需要边读 stdout 边缩放，不能整段缓冲） | 可 | 可做兜底；需自算帧数/循环；开销 80ms+ |

### 5.1 限额实测（release）

```text
long.webp (120x90, 320 帧 50ms)  —— 三个后端均：
  frames_on_disk: 320  kept: 300  truncated_at_300: true  cycle_ms: 15000
  memory: total=12960000 bytes (12.36 MiB)
  decode_ms / peak WS: rune-codecs 48.2ms/19.8MiB, image 37.8ms/19.8MiB, rune-image 66.2ms/32.9MiB
long.apng (120x90, 320 帧 50ms) —— 三个后端均 kept=300 truncated=true cycle=15000 12.36MiB：
  decode_ms / peak WS: rune-codecs 36.4ms/20.1MiB, image 22.6ms/19.7MiB, rune-image 50.7ms/33.0MiB

big_edge.webp (2400x1600, 3 帧 1000ms) —— 三个后端均：
  source: 2400x1600  target: 2048x1365 (scale=0.8533, shrink_steps=0)  output: 2048x1365
  frames: 3  total=33546240 bytes (31.99 MiB)
  decode_ms / peak WS: rune-codecs 369.3ms/83.3MiB, image 333.4ms/74.9MiB, rune-image 441.9ms/114.0MiB
big_edge.apng (2400x1600, 3 帧) —— 同目标/内存：
  decode_ms / peak WS: rune-codecs 424.2ms/89.8MiB, image 307.5ms/86.6MiB, rune-image 440.6ms/114.0MiB

budget_anim.webp (1024x1024, 70 帧 ~28.6ms)：
  rune-codecs / image：target 768x768 (scale=0.75, shrink_steps=1)  kept=70
    total=165150720 bytes (157.50 MiB)  budget_exceeded_after_min_scale=false  cycle_ms=1999
    decode_ms / peak WS: rune-codecs 1750.8ms/180.5MiB, image 1819.7ms/176.1MiB
  rune-image：target 768x768 但 kept=1（frame_count 回退），total=2.25 MiB, cycle_ms=100
    decode_ms=598.1ms  peak WS=278.0MiB
    notes: rune-image returned only 1 of 70 frames (is_animated=false); eager animation budget ...
           decoder produced 1 of 70 expected frames
```

（`big_edge.*` 在旧版 300 帧/256 MiB 下不触发缩步，仅验证 2048 长边；缩步预算由 `budget_anim.webp` 验证。）

## 6. 性能与内存量级（release，进程内热身后 `bench`，含文件读取）

| 文件 | 后端 | 帧数 (kept) | avg ms (min~max) | CLI 峰值工作集 |
| --- | --- | --- | --- | --- |
| `anim_lossless.webp` 160×120×10 | `rune-codecs` | 10 | **1.12** (1.02~1.33) | 7.8 MiB |
| | `image` | 10 | 0.94 (0.91~1.03) | 7.8 MiB |
| | `webp-ffi` | 10 | 1.54 (1.47~1.71) | 8.3 MiB |
| | `rune-image` | 10 | 3.06 (2.76~3.48) | 9.1 MiB |
| | `ffmpeg` | 10 | 81.5 (78.5~85.4) | 9.1 MiB |
| `anim_lossy.webp` 160×120×10 | `rune-codecs` | 10 | 5.23 (5.00~5.98) | 7.9 MiB |
| | `image` | 10 | 5.23 (4.72~5.51) | 8.3 MiB |
| | `webp-ffi` | 10 | 2.84 (2.60~3.17) | 8.5 MiB |
| | `rune-image` | 10 | 7.13 (6.81~7.77) | 9.2 MiB |
| | `ffmpeg` | 10 | 88.2 (84.8~93.6) | 9.1 MiB |
| `anim_mixed.webp` 160×120×10 | `rune-codecs` | 10 | 1.30 (1.12~2.11) | 10.0 MiB |
| | `image` | 10 | 1.18 (1.10~1.37) | 10.1 MiB |
| | `webp-ffi` | 10 | 1.93 (1.79~2.12) | 10.6 MiB |
| | `rune-image` | 10 | 3.49 (3.28~3.88) | 9.3 MiB |
| | `ffmpeg` | 10 | 88.0 (84.9~90.7) | 11.6 MiB |
| `anim.apng` 160×120×10 | `rune-codecs` | 10 | 2.68 (2.51~2.93) | 10.7 MiB |
| | `image` | 10 | 1.39 (1.30~1.58) | 10.6 MiB |
| | `rune-image` | 10 | 4.85 (4.56~5.17) | 11.3 MiB |
| | `ffmpeg` | 10 | 80.2 (77.2~82.2) | 11.7 MiB |
| `anim_mixed.apng` 160×120×10 | `rune-codecs` | 10 | 2.90 (2.80~2.99) | 10.9 MiB |
| | `image` | 10 | 1.70 (1.61~1.84) | 10.7 MiB |
| | `rune-image` | 10 | 4.82 (4.53~5.08) | 11.4 MiB |
| | `ffmpeg` | 10 | 80.7 (78.8~82.5) | 11.7 MiB |
| `anim.avif` 160×120×10 | `av1oxide` | 10 | **5.41** (5.20~5.51) | 12.7 MiB |
| | `ffmpeg` | 10 | 88.0 (87.0~89.3) | 9.2 MiB |
| | `rune-image` | — | 报错（animated AVIF 不支持） | — |
| `anim_gradient.avif` 160×120×10 | `av1oxide` | 10 | 2.79 (2.76~2.83) | 12.2 MiB |
| | `ffmpeg` | 10 | 86.3 (85.8~86.9) | 9.2 MiB |
| 静态 `still.avif` | `av1oxide` | 1 | **1.26** (1.13~1.44) | 9.7 MiB |
| | `rune-image`（WIC） | 1 | 6.03 热 / 首次 ~102 ms | 25.0 MiB |
| | `ffmpeg` | 1 | 63.0 (59.4~70.0) | 8.9 MiB |
| 静态 `still_lossless.webp` | `rune-codecs` / `image` / `webp-ffi` / `rune-image` | 1 | 0.31 / 0.26 / 0.28 / 0.56 | 8.7~8.8 MiB |
| 静态 `still_alpha.webp` | 同上 | 1 | 0.10 / 0.13 / 0.20 / 0.40 | 8.8~8.9 MiB |
| 静态 `still_lossy.webp` | 同上 | 1 | 0.49 / 0.52 / 0.28 / 0.66 | 8.7~8.9 MiB |
| 静态 WebP（任意） | `ffmpeg` | 1 | ~61 (54~66) | 9.1 MiB |

- 小图解码全部在毫秒级（AVIF 10 帧 5 ms，APNG 1~3 ms，WebP 1~5 ms）；ffmpeg 子进程是 ~80~90 ms/次（两次进程启动主导）。
- 大图/多帧内存：`budget_anim.webp` 157.5 MiB 输出帧时进程峰值 176~181 MiB（`rune-image` 回退单帧但峰值 278 MiB）；`big_edge.*` 32 MiB 输出帧时峰值 75~90 MiB（`rune-image` 114 MiB）。生产必须把底层源画布（2400×1600 RGBA ≈ 15.4 MiB ×2/3 缓冲）、编码字节副本和 `Pixels` 副本计入预算，并考虑 `max_edge` 传面板尺寸（同上一 spike 建议）。
- 说明：以上为单次 CLI 进程 `K32GetProcessMemoryInfo` 峰值（包含二进制加载/运行时开销），不同后端二进制大小不同会影响基线（`rune-image` 二进制更大）；耗时受机器瞬时负载影响，仅作量级参考。

## 7. 二进制体积影响（release 默认 profile，MSVC x64，临时探针工程）

在 `C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-size-probe\` 用最小 `main` 只调用对应解码路径编译，测 exe 大小（未 strip；对比相对量级）：

| 探针（包含的解码能力） | 大小 | 相对 ffmpeg-only 基线 |
| --- | --- | --- |
| `probe_ffmpeg`（仅 `std::process::Command`） | 240,128 B (234.5 KiB) | 基线 |
| `probe_rune_codecs`（`rune-webp` 静态+动图 + `rune-codecs` APNG） | 366,080 B (357.5 KiB) | **+123 KiB** |
| `probe_webp`（`webp 0.3.1` + `libwebp-sys 0.9.6` C 静态库） | 407,552 B (398 KiB) | +164 KiB |
| `probe_image`（`image 0.25.10` webp + png；静态 WebP + 动图 WebP/APNG） | 637,952 B (623 KiB) | **+389 KiB** |
| `probe_rune_image`（`rune-image` webp+png+animated+icc） | 1,192,448 B (1,164.5 KiB) | +930 KiB |
| `probe_av1oxide`（静态 + 动画 AVIF） | 11,114,496 B (**10,854 KiB ≈ 10.6 MiB**) | **+10.6 MiB** |
| `spikes/animated-formats/target/release/animated-formats.exe`（全部后端+CLI） | 13,422,080 B (13,107.5 KiB ≈ 12.8 MiB) | 约合全部之和 |

推荐组合的体积影响：
- **WebP + APNG 用 `image`（webp+png）**：约 +0.4 MiB（623 KiB 探针）；若换用 **Rune 第一方 codecs**：约 +0.12 MiB（357.5 KiB），且不引入新的第三方 crate/许可证。
- **AVIF 用 `av1oxide`**：约 **+10.6 MiB**（二进制最大头）；若不想增加这 10.6 MiB，可仅对 AVIF 走 ffmpeg 子进程（二进制几乎不增，代价是 ~80~90 ms/次启动开销与 GPL ffmpeg 依赖，项目本来就要随包分发 FFmpeg/libmpv）。

## 8. 许可证汇总（供后续第三方声明登记）

| 组件 / crate | 版本 | 许可证 | 说明 |
| --- | --- | --- | --- |
| `rune-image` / `rune-webp` / `rune-codecs` | 固定 rev `60cc4d6…` | **MIT** | Rune workspace `license = "MIT"`；`rune-webp` 零依赖，`rune-codecs` 仅依赖同仓库 `rune-deflate`（MIT） |
| `image` | `0.25.10` | **MIT OR Apache-2.0** | 推荐 WebP+APNG 方案 |
| `image-webp` | `0.2.5` | **MIT OR Apache-2.0** | `image` 的 WebP 解码（纯 Rust） |
| `png` | `0.18.1` | **MIT OR Apache-2.0** | `image` 的 PNG/APNG 解码；本 spike CLI 也用它写帧 PNG |
| `av1oxide` | `0.6.2` | **BSD-2-Clause** | 纯 Rust AV1/AVIF 解码（dav1d 重实现；LICENSE 含 VideoLAN/dav1d 版权）；README 列出的传递依赖：`bytemuck` Zlib OR Apache-2.0 OR MIT、`crossbeam-utils`/`parking_lot`/`rayon-core`/`indexmap` MIT OR Apache-2.0、`memchr` Unlicense OR MIT、`rustc-hash` Apache-2.0 OR MIT、`libm` MIT、`flate2` MIT OR Apache-2.0 |
| `webp` | `0.3.1` | **MIT OR Apache-2.0** | 不安全/不推荐（见下） |
| `libwebp-sys`（经 `webp` 解析） | `0.9.6` | 绑定 **MIT**；vendored libwebp **BSD-3-Clause** + `PATENTS` | vendored libwebp **1.3.1**（2023-06-23，早于 1.3.2 的 CVE-2023-4863 修复），Google 版权；`webp` 声明 `^0.9.3`，实际解析到 0.9.6 |
| `libwebp-sys` | `0.14.5`（未构建） | 绑定 **MIT**；vendored libwebp **BSD-3-Clause**（v1.6.0，`vendor/README.md`） | 若需要 libwebp FFI，优先评估此版本（未验证） |
| `dav1d` / `dav1d-sys` | `0.11.0` / `0.8.3`（未构建） | 包装 **MIT**；libdav1d 本身 **BSD-2-Clause** | `image/avif-native` 依赖；本机缺 pkg-config/libdav1d 构建失败；`mp4parse 0.17` 许可证需在引入时另行核对 |
| `avif-rs`（未构建） | `26.10.3` | 包装 **Apache-2.0**；预编译 bundle 含 libavif **BSD-2-Clause**、SVT-AV1 **BSD-3-Clause**、dav1d **BSD-2-Clause** 等（以 bundle 内声明为准） | 本机无 libclang、未验证 |
| `ffmpeg` / `ffprobe`（外部进程） | 本机 9.1 full build | **GPLv3**（`--enable-gpl --enable-version3`） | 不链接进本程序，但分发该二进制需履行 GPLv3 源码/许可义务；项目已有 libmpv/FFmpeg 合规计划 |
| 其他传递 Rust crates（image/png/av1oxide 等） | — | 需在 Phase 1 用 `cargo deny`/`cargo about` 生成完整清单 | 本次只核对了直接依赖与关键原生库 |

## 9. 已知坑 / 实现注意点

1. **`rune-image` 高层 API 不适合严格旧版语义**：预乘 mip 往返误差（半透明 ±1~2，α 越小越差）、不暴露 loop/帧元数据、eager mip 预算（`w*h*16/3`）超 256 MiB 直接退回单帧且峰值高（278 MiB）；要用 Rune 生态请直接用 `rune-webp` + `rune-codecs`。
2. **`rune-webp` 默认 ANIM 背景色**：会用文件背景色清 dispose-background（ffmpeg 编码器写 opaque white → 与 libwebp/ffmpeg 差 127）；必须 `set_background_color([0,0,0,0])`。`image-webp` 默认清透明且 `image` 包装未暴露 setter，行为与 libwebp 一致。
3. **APNG 0 延迟被 ffmpeg 改写**：ffprobe 报 66.67 ms（1/15 s），不是 0；用 ffmpeg 兜底必须直接解析 `fcTL`（本 spike `apng_frame_delays_ms`），否则旧版归一化得到 67 ms 而非 100 ms。
4. **AVIF 动画轨选择**：ffmpeg `avif` muxer 输出 still 主图流 `v:0` + 动画轨 `v:1`；默认 `ffmpeg -i` 取 `v:0` 只有 1 帧。必须按 `nb_frames>1`/显式 `-map` 取动画轨，或让解码库走 `moov/trak`（`av1oxide` 的 `parse_movie().prefers_tracks()` 会优先轨）。
5. **AVIF 颜色转换**：ffmpeg 生成文件的 `nclx` 未指定 matrix/primaries/transfer（=2）且 limited range；`av1oxide`/ffmpeg/WIC 在 4:2:0 色度上采样和 YUV→RGB 约定上不同（testsrc2 边缘最大差 154~226，平滑渐变 ≤5）；若产品需要与旧版/SkiaSharp/libwebp 像素一致，需确认目标色彩管线或统一 YUV→RGB 实现。**不要**把 RGB 差异误判为 AV1 解码错误（YUV 平面已证 0 差）。
6. **OVER 混合舍入**：WebP/APNG 的半透明 OVER 合成各实现不同（libwebp 近似整数混合、`rune-webp` 整数舍入、`image-webp`/`image` f32 公式、`image` APNG 的 `Rgba::blend` 还会出现 alpha 191 vs 192）；对拍必须允许 ±1~2 或统一用参考实现。Source/overwrite 帧与无损解码可做到 0 差。
7. **有损 WebP 的色度上采样族差异**：`image-webp` == libwebp（有损静态/动画 0 差），`rune-webp` ≈ ffmpeg 原生（≤3），两者与对方族在锐利色边最大差 154~191；参考帧选谁决定验收阈值。`image-webp` 支持 `UpsamplingMethod` 选项（本次未测其他选项）。
8. **`webp` crate 0.3.1 的问题**：一次解全部帧（无法流式截断）、vendored libwebp 1.3.1 有已知 CVE（1.3.2 修复 CVE-2023-4863）、`webp` 的 `AnimDecoder` 在 `GetNext` 失败时静默跳过；不要直接用于生产。`libwebp-sys 0.14.5` 的 `WebPAnimDecoderGetNext` 可流式且 vendored libwebp 1.6.0，但本次未测。
9. **Rune-image AVIF 依赖系统扩展**：`avif` feature 非默认；Windows 走 `dav1d.dll`→`heif.dll`→WIC，本机靠已装的 `Microsoft.AV1VideoExtension`/`Microsoft.HEIFImageExtension` 才能解静态 AVIF；无这些扩展的机器会失败；且任何 Windows/Linux/Apple 路径都拒绝 animated AVIS。
10. **`image` APNG 16-bit 不支持**（`animatable_color_type` 直接报错，代码另有 `unreachable!` 注释）；若语料含 16-bit APNG 需用 `rune-codecs`（源码支持 16-bit，本 spike 未实测）或补丁。
11. **`image` 动画帧数需自算**：`image` 的公开 `WebPDecoder`/`PngDecoder` 不直接暴露总帧数（`image-webp::WebPDecoder::num_frames()` 被包装私有），本 spike 扫 WebP `ANMF` 数量与 PNG `acTL`；生产若依赖 `image` 需保留这个轻量解析或直接用 `image-webp`。
12. **WebP/APNG/AVIF 的 EXIF/ICC**：本 spike 动图路径未处理 ICC（`image`/`ffmpeg`/`av1oxide` 的色彩空间转换与 `rune-image` 的 `gamut` 不一致）、EXIF orientation、WebP XMP；静态 WebP 的 EXIF 在现有 `image-preview` spike 已处理。动图带旋转元数据时需决定是否像静态一样摆正（旧版 `AnimatedImage.Origin` 由绘制层应用）。
13. **ffmpeg 兜底内存**：本 spike `Command::output()` 整段缓冲 rawvideo（`budget_anim.webp` 达 280 MB），生产必须流式读 stdout、限制并发/超时并回收子进程；另外每次 2 个进程（ffprobe+ffmpeg）约 80~90 ms，仅适合兜底/校验或低频预览。
14. **`image` 的 `Limits`/Rune `DecodeLimits` 默认值不同**：Rune `rune-webp`/`rune-codecs` 默认 8192 边长/8192² 像素/256 MiB，可在分配前拒绝超大压缩炸弹；`image-webp` 有 `set_memory_limit`（TODO 部分分配未遵守）；本 spike 未系统做恶意输入/压缩炸弹/截断文件 fuzz 测试，Phase 1 需补预算与超时/取消。

## 10. 未验证项

- **AVIF alpha（静态与动图）**：ffmpeg `avif` muxer 实测不保留 alpha（`yuva420p` 输入产出的文件解出 alpha 全 255、pix_fmt yuv420p）；`av1oxide` 源码支持 `auxl` 辅助 alpha，但本次没有真实 alpha AVIF 语料验证。
- **AVIF 10/12-bit、HDR（PQ/HLG）、ICC、gain map、旋转/裁剪（irot/imir/clap）、grid**：未生成/未实测；仅验证 8-bit yuv420p 与一个 gbrp Identity 文件。
- **AVIF 非零循环次数/不规则帧时长（<20ms、>60000ms）**：本机只生成了统一 200 ms、Infinite 的 AVIF；时长归一化由公共单测覆盖，但未对 AVIF 容器做补丁实测。
- **标准 libavif/avifenc 产出的 AVIS**：只验证了 ffmpeg `avif` muxer 的「still 主图 + 动画轨」结构；其他编码器可能生成不同的品牌/轨道布局（`av1oxide` 按其 README 做了 6 个动画流一致性测试，但本 spike 未复现）。
- **APNG 16-bit、灰度/索引色/带 tRNS 的 APNG、非默认图（default image not part of animation）**：未生成实测；`rune-codecs` 声称支持 16-bit，`image` 明确返回不支持。
- **WebP VP8L 复杂特性、Lossy+ALPH 各种滤镜、EXIF/ICC/XMP 元数据、超大帧数**：只用了 ffmpeg 生成的常规素材；未测试恶意/截断文件、内存上限精确行为（`image-webp::set_memory_limit` 注释提到部分分配忽略）。
- **Rune-image 的 `with_stream_animations_over` 流式模式与 `AnimationControl`**：未实测；`Pixels::from_rgba` 实际 GPU 上传/纹理占用未在 Rune 窗口内跑（本 spike 只验证 headless 解码与类型 API）。
- **`libwebp-sys 0.14.5`、`image-webp` 的替代 `UpsamplingMethod`、`av1oxide` 的 `AvifDecodeConfig` 预算参数、`avif-rs`/`libavif-sys`/`jc-libavif-sys`**：未构建/未实测。
- **Android/跨平台**：只在 Windows x64 MSVC 验证；`av1oxide`/`rune-webp`/`rune-codecs`/`image*` 为纯 Rust，理论可移植；`webp` FFI 依赖 `cc`；Rune AVIF 在非 Windows 走不同动态库路径（`libdav1d.so.7`/`libheif`/Apple ImageIO），未验证。
- **旧 C# / SkiaSharp 动图 WebP/APNG/AVIF 行为的逐像素对照**：本 spike 只与 ffmpeg 参考对比；旧版 `AnimatedImageLoader` 是 SkiaSharp/GIF 路径，WebP/APNG/AVIF 在旧版的真实像素输出未运行对照（SkiaSharp 自带 libwebp/Wuffs，可能与 libwebp 或 ffmpeg 各有差异）。

## 11. 复现

```powershell
$env:GIT_CONFIG_COUNT="1"; $env:GIT_CONFIG_KEY_0="url.https://gh-proxy.com/https://github.com/.insteadOf"; $env:GIT_CONFIG_VALUE_0="https://github.com/"
$media = "C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media"

# 生成素材（ffmpeg 编码 + Rust 补丁 WebP/APNG）
cargo run --release --manifest-path spikes\animated-formats\Cargo.toml --bin make_assets -- $media

# 自动化对拍（11 个测试，release 约 7 秒）
$env:ANIMATED_FORMATS_MEDIA = $media
cargo test --release --manifest-path spikes\animated-formats\Cargo.toml -- --nocapture

# 手动对拍示例
$exe = "spikes\animated-formats\target\release\animated-formats.exe"
& $exe compare rune-codecs ffmpeg "$media\anim_mixed.webp"
& $exe compare image ffmpeg "$media\anim_mixed.apng"
& $exe compare av1oxide ffmpeg "$media\anim.avif"
& $exe decode rune-image "$media\budget_anim.webp"
```

本次实际运行结果：`cargo test --release` **11 passed / 0 failed**（约 7 秒）；`cargo check --features image-avif-native` 失败（错误见 §2.2）。
