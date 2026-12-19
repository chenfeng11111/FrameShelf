# Spike：图片/动图预览与 dHash 指纹（`image-preview`）

- 目录：`spikes/image-preview/`（独立 Cargo workspace，edition 2024；依赖 `skia-safe = "=0.159.0"`、`png = "=0.18.1"`）
- 结论：
  - **静态图降采样 + EXIF 方向校正：可行**（skia-safe 解码 → Skia 线性缩放 → 直通 alpha RGBA8；同时修正了旧版采样循环实际不生效的问题）。
  - **GIF 动图逐帧解码 + disposal 合成 + 限额策略：可行**（与 ffmpeg 解码参考帧逐像素一致；含 Keep / RestoreBGColor（透明背景）/ RestorePrevious 混合场景）。
  - **dHash 画面指纹：可行**，与旧版 `ThumbnailFingerprint.cs`（用原文件编译的 C# 程序）在 10 个测试文件上的 39 行输出**逐字节一致**。
  - **WebP（含动图）：当前环境未打通**。默认预编译 Skia 二进制不含 WebP 解码器；`webp-decode` feature 在 0.159.0 没有 Windows MSVC 预编译包，需从源码构建 Skia（本机缺 clang/gn/ninja，本次未验证）。需要 Phase 1 另选 WebP 方案（如 Rune 自带 `rune-image`/`rune-webp`、`image` crate 或 libwebp FFI）。
- 日期：2026-12-19；环境：Windows x64 MSVC，rustc/cargo 1.100.1，ffmpeg/ffprobe 9.1。

## 1. 使用的 API（skia-safe 0.159.0）

| 用途 | API / 类型 |
| --- | --- |
| 打开解码器 | `Codec::from_data_with_decoders(Data::new_copy(&bytes), &decoders)`；decoder 由 `codec::png_decoder::decoder()`、`gif_decoder`、`jpeg_decoder`、`bmp_decoder`、`wbmp_decoder`、`ico_decoder`（`webp_decoder` 需 feature）构造，类型为 `codec::codecs::Decoder` |
| 编码信息 | `codec.info() -> ImageInfo`、`codec.dimensions()`、`codec.encoded_format()`、`codec.origin() -> EncodedOrigin`（`swaps_width_height()`） |
| 降采样 | `codec.get_scaled_dimensions(desired_scale: f32)`（**参数是缩放比例**，0.5 = 一半） |
| 解码像素 | `codec.get_pixels_with_options(&ImageInfo::new((w,h), ColorType::RGBA8888, AlphaType::Premul, None), &mut buf, row_bytes, Option<&Options>)`；结果 `codec::Result::{Success, IncompleteInput, ...}` |
| 动图元数据 | `codec.get_frame_count()`、`codec.get_frame_info(index) -> Option<FrameInfo>`、`codec.get_repetition_count() -> Option<usize>`、`codec.is_animated()` |
| 动图选项 | `codec::Options { frame_index, prior_frame, zero_initialized, .. }`；`FrameInfo { rect: IRect, required_frame: i32, duration: i32, blend: Blend::{SrcOver,Src}, disposal_method: DisposalMethod::{Keep,RestoreBGColor,RestorePrevious}, ... }`；`NO_FRAME = -1` |
| 创建位图/画布 | `images::raster_from_data(&info, Data::new_copy(pixels), row_bytes)`、`surfaces::raster(&info, None, None)`、`surfaces::wrap_pixels(&info, &mut out, None, None)` |
| 缩放/绘制 | `Canvas::clear(Color::TRANSPARENT/WHITE)`、`Paint::set_anti_alias(true)`、`SamplingOptions::new(FilterMode::Linear, MipmapMode::None)`、`Canvas::draw_image_rect_with_sampling_options(&image, None, Rect::from_wh(w,h), sampling, &paint)`、`Surface::read_pixels` |
| PNG 写出 | `png::Encoder::new(BufWriter<File>, w, h)`，`set_color(ColorType::Rgba)`、`set_depth(BitDepth::Eight)`、`write_header()`、`write_image_data()` |
| 进程内存 | `kernel32!K32GetProcessMemoryInfo`（`src/mem.rs`，不引入额外依赖） |

## 2. 构建/网络坑（skia-bindings 预编译二进制）

- `skia-safe 0.159.0` 默认通过 `skia-bindings` 的 `binary-cache` 从 GitHub Release 下载预编译 Skia：
  `skia-binaries-0.159.0-3efd44b091e3bab76a56-x86_64-pc-windows-msvc-jpegd-jpege-pdf.tar.gz`（5,331,757 字节）。
- 本机直连 `github.com` 的 release asset（重定向到 `release-assets.githubusercontent.com`）多次卡死/连接重置（build 脚本的 `curl` 5 分钟只写了 0 字节；手动 GET 20 秒只下到 484 KB 后超时）。最终通过镜像把归档预先下载到临时目录，并设置：

  ```powershell
  $env:SKIA_BINARIES_URL = 'file://C:/Users/chenf/AppData/Local/Temp/opencode/skia-local/skia-binaries-{tag}-{key}.tar.gz'
  cargo build --release
  ```

  `skia-bindings` 源码支持 `SKIA_BINARIES_URL`（含 `file://`）。release 全量构建约 32 秒，产出 `image-preview.exe` 约 3.5 MB（静态链接所需 Skia 代码）。**注意**：构建脚本在 `SKIA_BINARIES_URL` 变化时会重新运行，若忘记设置会再次尝试直连 GitHub 并卡住；CI/构建机应缓存该归档或预置 `SKIA_BINARIES_URL`。
- feature key 由 Skia features 决定：默认 `jpegd-jpege-pdf`；开启 `webp-decode` 后为 `jpegd-jpege-pdf-webpd`，该资产在 0.159.0 release 返回 **HTTP 404**（实测 HEAD）。没有预编译包时 `skia-bindings` 会退回从源码构建 Skia；本机 `clang`/`gn`/`ninja`/`cl` 均不在 PATH（`python` 只有 WindowsApps 占位），因此未尝试/未验证源码构建。

## 3. 关键坑与实现要点

### 3.1 skia-safe 0.159 API 差异

- `ColorType` 变体是全大写：`RGBA8888`、`BGRA8888`（不是旧教程里的 `Rgba8888`）。
- 解码器模块在 `skia_safe::codec::{png_decoder, gif_decoder, ...}`，而 `Decoder` 类型在 `skia_safe::codec::codecs::Decoder`（两处容易搞混）。
- `Image::from_raster_data`、`Surface::new_raster`、`Surface::new_raster_direct` 已标记 deprecated；实际使用 `images::raster_from_data`、`surfaces::raster`、`surfaces::wrap_pixels`。
- `Codec::from_stream(&mut File, ...)` 在本机对动态 GIF **解析异常**：`get_frame_count()` 返回 1、`is_animated()` 为 `Unknown`、`get_repetition_count()` 为 `None`、拿不到 `FrameInfo`（`animate` 报 `no frame metadata available`）。改用 `Codec::from_data_with_decoders(Data::new_copy(&fs::read(path)?), &decoders)` 后立刻恢复：同一 `sample.gif` 解析出 15 帧。代价是整文件读入内存（当前实现 `fs::read` + `Data::new_copy` 有短暂 2 倍文件大小峰值），生产实现需要注意大文件内存或排查 `RustStream` 长度（`usize::MAX`）问题。
- 旧版 C# 使用 `SKCodec.Create(stream)` + `SKBitmap.Decode`，在 SkiaSharp 4.159.0 上同一 GIF 的 `AnimatedImageLoader.Load` 正常得到 15 帧（见 §6），说明是 skia-safe 的流适配问题而非 Skia 本身。

### 3.2 静态图：采样、缩放与 EXIF 方向

- `codec.get_scaled_dimensions(desired_scale)` 的实参是**缩放比例**：`info big.jpg` 实测 `scaled_dimensions(0.5)=3000x2000`、`scaled_dimensions(2.0)=6000x4000`。
- 旧版 `SkiaImageLoader.GetSampleSize` 把 `1, 2, 4, ...`（当作 sampleSize）传给 `SKCodec.GetScaledDimensions(desiredScale)`。用原始 `SkiaImageLoader.cs` 在临时 C# 工程实测：`Load(big.jpg, maxPixels=4096)` 与 `Load(big.jpg, maxPixels=1024)` 都返回 **6000x4000 全尺寸位图**，即旧版采样循环因 scale >= 1 永远返回原尺寸而实际上从不降采样。
- 本 spike 的 `static` 策略：
  1. 若原图长边 <= `max_edge`，采样因子 1；
  2. 否则取最大 2 的幂采样因子 `s <= 64`，使 `get_scaled_dimensions(1/s)` 的长边仍 >= `max_edge` 且确实小于原尺寸（避免解码超过目标太多，也避免过度缩小后再放大）；
  3. 用 codec 采样尺寸直接解码为 `RGBA8888 + Premul`；
  4. 若采样后长边仍 > `max_edge`（如 6000x4000 在 `max_edge=4096` 时 s=1），用 Skia 画布双线性缩放到精确长边上限（`fit_long_edge`，另一维四舍五入）；
  5. `unpremultiply()` 转直通 alpha RGBA8；按 `codec.origin()` 做 EXIF 方向变换（8 种 orientation 全部实现：`TopLeft/TopRight/BottomRight/BottomLeft/LeftTop/RightTop/RightBottom/LeftBottom`，交换宽高的四种会同时交换输出宽高）。
- 实测：
  - `big.jpg`（6000x4000）`--max-edge 1024`：`codec_sample_size=4` → 解码 1500x1000 → 缩放到 **1024x683**，输出 2.67 MiB RGBA，峰值工作集 20.0 MiB，解码约 54–76 ms。
  - `big.jpg` `--max-edge 4096`：`codec_sample_size=1`（2 倍采样后长边 3000 < 4096 被拒绝）→ 解码全尺寸 6000x4000（约 96 MiB premul）→ 缩放到 **4096x2731**，输出 42.7 MiB，峰值工作集 **231.9 MiB**，解码约 372–509 ms。这是内存热点：若面板实际不需要 4096 长边，应传更小的 `max_edge`（旧版传入的是面板像素尺寸）；或进一步调整策略允许采样到略小于上限的尺寸（如 3000x2000）以换取内存，代价是分辨率低于上限。
- EXIF 方向：用 PowerShell 给 `asym_base.jpg`（400x300，左上象限红色其余蓝色）注入 EXIF Orientation=6 → `exif6_asym.jpg`。Skia 报告 `exif_origin: RightTop`、`swaps_width_height=true`；`static` 输出 300x400，用 ffmpeg `scale=2:2:flags=area` 取四象限平均 RGBA：

  ```text
  top-left  RGBA=0,0,253,255      (蓝)
  top-right RGBA=253,0,1,255      (红)   <- 原左上红象限旋转 90° CW 到右上
  bot-left  RGBA=0,0,254,255      (蓝)
  bot-right RGBA=0,0,254,255      (蓝)
  ```

  说明方向变换方向正确（顺时针 90°）。旧版 `SkiaImageLoader` 返回 `(bitmap, origin)` 由绘制层应用方向；本 spike 直接输出摆正后的像素，方便交给 Rune `Pixels`。
- `codec.info()` 给出的原生颜色类型在本机是 `BGRA8888`，我们统一请求 `RGBA8888` 输出；解码在 premultiplied 空间里做缩放，最后才转直通 alpha。

### 3.3 动图：逐帧解码、disposal 状态机与内存限额

- `FrameInfo` 提供每帧：`rect`（相对画布的更新矩形）、`duration`（ms）、`blend`（`SrcOver`/`Src`）、`disposal_method`（`Keep`/`RestoreBGColor`/`RestorePrevious`）、`required_frame`（`-1` 表示独立帧）。
- 当前 Skia 的 GIF 解码器实际是 SkWuffs（Wuffs）：查 Skia 源码 + 实测确认：
  - 当 `required_frame != NO_FRAME` 时，解码器按 `SrcOver` 把本帧增量绘制到目标缓冲（目标缓冲被假定已经过上一帧 disposal 处理）；
  - 当 `required_frame == NO_FRAME`（独立帧）时，解码器会先**填零整个目标缓冲**再 `Src` 绘制。
- 显式合成状态机（`src/animated.rs`）：
  - `canvas`（premul RGBA 全画布）初始全透明；
  - 进入第 `i` 帧前，先应用第 `i-1` 帧的 disposal：`Keep` 不动；`RestoreBGColor` 把上一帧 `rect` 清为透明（与 legacy 注释 “cleared to the BackGround color (transparent)” 一致）；`RestorePrevious` 恢复绘制上一帧前保存的快照；
  - 若第 `i` 帧自身 disposal 为 `RestorePrevious`，保存当前 `canvas` 快照；
  - `work = canvas.clone()`，调用 `get_pixels_with_options`，`Options.frame_index = i`，`prior_frame = Some(j)`，其中 `j` 取 `[required_frame, i)` 中最后一个 disposal != `RestorePrevious` 的帧（`required_frame == NO_FRAME` 时取 `i-1`）——Skia 要求 `prior_frame` 不能是 `RestorePrevious` 且不能小于 `required_frame`；解出来后 `swap(canvas, work)`；
  - 每帧快照：必要时用 Skia 线性缩放（premul）到目标尺寸 → `unpremultiply` → 应用 `origin` → 存入 `frames: Vec<RgbaImage>`。
- 限额策略（复刻 `AnimatedImageLoader` 常量与公式；`src/animated.rs`）：
  - **帧数**：`kept = min(frameCountOnDisk, frameInfoCount, 300)`；超出 300 帧只保留前 300 帧（`truncated_at_300=true`），`cycle_ms` 只累计保留帧；
  - **长边**：`maxPixels = min(用户 max_edge, 2048)`；`scale = min(1, maxPixels / max(w,h))`；
  - **内存预算**：256 MB；`while scale > 0.02 && round(w*scale)*round(h*scale)*kept*4 > 256 MiB { scale *= 0.75 }`（四舍五入取远离零，同 C# `MidpointRounding.AwayFromZero`）；若缩到 0.02 仍超预算，保留该尺寸并标记 `budget_exceeded_after_min_scale=true`（不会截断帧——这是旧版行为，极端超长/超大动画仍可能超 256 MiB，Phase 1 可考虑更严格策略）；
  - **帧时长**：`<20 ms` → 100 ms；`>60000 ms` → 60000 ms（`NormalizeDuration`）；
  - **循环**：`repetition_count=None`（无限）→ `infinite`；`Some(n)` → `n+1` 次（GIF 的 n 表示额外重复次数）。
- 实测限额输出（release）：

  ```text
  long.gif (120x90, 320 帧): frames_on_disk: 320 kept: 300 truncated_at_300: true cycle_ms: 12000
                             memory: frame=43200 bytes total=12960000 bytes (12.36 MiB)
                             decode_ms: 21.018  peak_working_set=17.5 MiB
  big_edge.gif (2400x1600, 3 帧): source: 2400x1600 target: 2048x1365 (scale=0.8533, shrink_steps=0)
                             memory: total=33546240 bytes (31.99 MiB) decode_ms: 138.726
                             peak_working_set=81.8 MiB
  big_anim.gif (2048x2048, 20 帧): source: 2048x2048 target: 1536x1536 (scale=0.7500, shrink_steps=1)
                             memory: frame=9437184 bytes total=188743680 bytes (180.00 MiB)
                             budget_exceeded_after_min_scale=false
                             decode_ms: ~1053–1133 ms (bench avg 1092.8 ms) peak_working_set=236.4 MiB
  ```

  `big_anim.gif` 初始 2048x2048×20 帧 = 320 MiB > 256 MiB，按 0.75 缩一步到 1536x1536（180 MiB）后满足预算；进程峰值约 236 MiB（180 MiB 输出帧 + 两个 2048x2048 源画布缓冲 32 MiB + 文件数据副本 + Skia 开销）。
- 时长归一化实测（临时脚本把 `sample.gif` 前 3 帧 GCE delay 改为 1、0、7000 厘秒 → `delay_test.gif`）：

  ```text
  cycle_ms: 61400
    frame 00: duration=100ms (raw=10ms)
    frame 01: duration=100ms (raw=0ms)
    frame 02: duration=60000ms (raw=70000ms)
  ```

## 4. 动图与 ffmpeg 参考解码对拍

参考帧由 `ffmpeg -i <gif> -fps_mode passthrough -pix_fmt rgba ref-<name>/frame_%04d.png` 生成，用本工具的 `diff` 命令逐像素比较（透明像素 RGB 忽略，有效像素通道差 0 才算通过）：

| 文件 | 说明 | 结果 |
| --- | --- | --- |
| `sample.gif` | ffmpeg 生成 15 帧 240x180 testsrc2 GIF；每帧带透明索引、局部更新矩形，disposal 全为 Keep（=1），`required_frame` 逐帧递增 | **15/15 帧 `mismatched_pixels=0 max_channel_delta=0 identical=true`** |
| `disp3.gif` | 临时脚本把第 1..14 帧 disposal 改为 3（RestorePrevious），帧数据不变 | **15/15 帧完全一致** |
| `mixed.gif` | disposal 序列 `0,1,2,3,1,2,3,1,2,3,1,2,3,1,2`（Keep / RestoreBGColor / RestorePrevious 混合，帧均带透明） | **15/15 帧完全一致**（`restore_bg_frames=5 restore_previous_frames=4`） |
| `disp2.gif` | 所有帧 disposal=2（RestoreBGColor）；第 0 帧**无透明标志**、GIF 全局背景色索引 255 = 不透明绿色 `(0,255,0)` | 9/15 帧与 ffmpeg 不同：ffmpeg 按 GIF 逻辑背景色把上一帧矩形恢复为不透明绿色；Skia/旧版语义是清为**透明**。两者在都有效的 6423 个像素上 RGB 完全一致（`diff_in_both=0`），透明/背景区域不同属于语义差异而非合成错误 |

`mixed.gif` 含 RestoreBGColor 且与 ffmpeg 完全一致，是因为 ffmpeg 生成的第 1..14 帧带透明索引（transparent flag=1），ffmpeg 此时也按透明清背景。结论：对真实带透明的 GIF，我们的显式 disposal 状态机与 ffmpeg 逐像素一致；`RestoreBGColor` 在“背景色为不透明”时 Skia（透明）与 ffmpeg（GCT 背景色）存在已知差异，浏览器行为通常按透明处理，与旧版 SkiaSharp 一致。为对拍构造的 `disp2/disp3/mixed/delay_test.gif` 均由临时 PowerShell 脚本改 GCE 字节生成，不在仓库内。

`animate` 对 `sample.gif` 的实测输出：

```text
file: ...\sample.gif
format: GIF  is_animated: Yes  exif_origin: TopLeft
source: 240x180  target: 240x180 (scale=1.0000, shrink_steps=0)  output: 240x180
frames_on_disk: 15  kept: 15  truncated_at_300: false  cycle_ms: 1500  repetition_count: None  play_count: infinite
memory: frame=172800 bytes  total=2592000 bytes (2.47 MiB)  budget=268435456 bytes (256 MiB)  budget_exceeded_after_min_scale=false
composition: restore_bg_frames=0 restore_previous_frames=0 prior_frame_used=14 skia_required_frame_used=1
decode_ms: 4.918
  frame 00: rect=(0,0,240,180) duration=100ms (raw=100ms) blend=SrcOver disposal=Keep required_frame=-1
  ...
  frame 14: rect=(0,6,240,180) duration=100ms (raw=100ms) blend=SrcOver disposal=Keep required_frame=13
```

`sample.gif` 的 15 帧 PNG 输出在 `C:\Users\chenf\AppData\Local\Temp\opencode\frameshelf-spike-out\gif-sample\`。

## 5. dHash 指纹（复刻旧版）

算法（`src/fingerprint.rs`，逐行对应 `legacy/wpf/src/FrameShelf.App/Services/ThumbnailFingerprint.cs`）：

1. 用 `Codec`（当前实现经 `from_data_with_decoders`）解码到 codec 原生 `ImageInfo`（原尺寸、原生颜色类型；**不应用 EXIF origin**，因为 C# `SKBitmap.Decode(codec)` 也不应用）。
2. 目标画布 9x8 `RGBA8888 / Opaque`，`clear(白)`，`Paint` 仅设 `anti_alias=true`，`SamplingOptions(FilterMode::Linear)`，把源图整幅 `draw_image_rect` 到 (0,0,9,8)。
3. 读回 RGBA 字节，亮度 `(R*299 + G*587 + B*114) / 1000`（整数除法，截断）。
4. 每行 9 像素，比较 `(x)` 与 `(x+1)`：`left > right` 时置位 `1u64 << (y*8 + x)`；共 8 行×8 比较 = 64 位。
5. `Distance = (a ^ b).count_ones()`；`SimilarityPercent = round((64 - distance) * 100 / 64)`，f64 `round()` 即远离零舍入，对应 C# `MidpointRounding.AwayFromZero`；`IsSimilar = distance <= 10`；阈值百分比 = 84%。文件不存在/非图片/解码失败返回 `None`。

### 与旧 C# 实现的实际对拍

为了验证“与旧算法一致”，在临时目录 `C:\Users\chenf\AppData\Local\Temp\opencode\legacy-dhash-runner\` 创建了一个 .NET 10 控制台工程，**直接 `<Compile Include>` 链接仓库里的原始 `ThumbnailFingerprint.cs`**（未修改、未复制进仓库），引用 NuGet 缓存中的 `SkiaSharp 4.159.0` / `SkiaSharp.NativeAssets.Win32 4.159.0`，对同一批文件调用 `ThumbnailFingerprint.TryCompute / Distance / SimilarityPercent / IsSimilar`。两边输出（仅统一 `True/true` 大小写）用 `Compare-Object` 比较：

```text
IDENTICAL: legacy C# output == Rust output (39 lines)
```

测试素材（临时生成于 `frameshelf-spike-media`）与指纹：

| 文件 | 说明 | Rust dHash | 旧 C# dHash |
| --- | --- | --- | --- |
| `gradient.png` | 240x135 水平黑→白渐变 PNG | `0x0000000000000000` | 同 |
| `gradient_small.png` | 96x54 同型渐变 PNG | `0x0000000000000000` | 同 |
| `frame_a.png` | testsrc2 单帧 PNG | `0x1818189818185a19` | 同 |
| `frame_a.jpg` | 同一帧 JPEG q=3 | `0x1818189818185a19` | 同 |
| `frame_b.png` | testsrc2 另一时刻帧 PNG | `0x1898181818191019` | 同 |
| `checker_like.png` | smptebars 160x160 PNG | `0x141449dddddddddd` | 同 |
| `uniform_blue.png` / `uniform_red.png` | 纯色 64x64 | 都是 `0x0` | 同 |
| `exif6_asym.jpg` / `exif6.jpg` | 注入 EXIF Orientation=6 的 JPEG | `0x0000000018181818` / `0x1858181818181818` | 同 |
| `missing.png`、`corrupt.mp4` | 不存在 / 非图片 | `<undecodable or missing>` | 同 |

相似度/距离（Rust 与旧 C# 完全一致，节选）：

```text
bits=64 max_similar_distance=10 similarity_threshold=84%
gradient.png vs gradient_small.png:      distance=0  similarity=100% similar=true
frame_a.png vs frame_a.jpg:              distance=0  similarity=100% similar=true   # 同一帧 JPEG 重编码
frame_a.png vs frame_b.png:              distance=6  similarity=91%  similar=true   # 相近帧
gradient.png vs frame_a.png:             distance=20 similarity=69%  similar=false  # 不相似
frame_a.png vs checker_like.png:         distance=25 similarity=61%  similar=false
gradient.png vs checker_like.png:        distance=37 similarity=42%  similar=false
uniform_blue.png vs uniform_red.png:     distance=0  similarity=100% similar=true   # 纯色画面无结构，无法区分
```

注意：dHash 对 EXIF 旋转不敏感（与旧版一致，因为两边都直接用 codec 原生像素）；`frame_a.png` 与 `frame_a.jpg` 得到相同指纹说明 JPEG 压缩伪影在 9x8 线性缩放后不影响指纹。

## 6. 与旧 C# 实现的差异与对照

用临时 C# 工程（`legacy-image-runner`，直接链接原始 `SkiaImageLoader.cs`、`AnimatedImage.cs`、`AnimatedImageLoader.cs`）运行旧实现：

```text
legacy SkiaImageLoader.Load(big.jpg, maxPixels=4096) => bitmap=6000x4000 colortype=Bgra8888 alpha=Opaque origin=TopLeft
legacy SkiaImageLoader.Load(big.jpg, maxPixels=1024) => bitmap=6000x4000 colortype=Bgra8888 alpha=Opaque origin=TopLeft
legacy SkiaImageLoader.Load(exif6_asym.jpg, maxPixels=4096) => bitmap=400x300 colortype=Bgra8888 alpha=Opaque origin=RightTop
legacy AnimatedImageLoader.Load(sample.gif, maxPixels=2048) => frames=15 size=240x180 playCount=infinite cycle=1500ms origin=TopLeft
legacy AnimatedImageLoader.Load(disp3.gif, maxPixels=2048) => frames=15 size=240x180 playCount=infinite cycle=1500ms origin=TopLeft
```

| 方面 | 旧 C# | Rust spike | 影响/建议 |
| --- | --- | --- | --- |
| 静态图降采样 | `GetSampleSize` 误把 sampleSize 当 `desiredScale` 传给 `GetScaledDimensions`，实测始终返回全尺寸（`big.jpg` 6000x4000 即使 maxPixels=1024） | 正确传 `1/sample` 并加 Skia 线性缩放到长边上限；`big.jpg` max_edge=1024 解码 1500x1000 → 输出 1024x683 | 行为更符合设计（长边 ≤ 上限、内存更低）；输出与旧版全尺寸位图在视觉上等价但像素尺寸不同（预览本来就按面板绘制，影响可接受） |
| EXIF 方向 | `Load` 返回原始方向位图 + `SKEncodedOrigin`，由绘制层应用变换 | 直接输出摆正后的像素并交换宽高 | Rune 侧不需要再关心 origin；与 dHash 忽略方向的行为区分开 |
| 静态输出格式 | `BGRA8888`（Opaque/Premul，按 image 原生 alpha） | 统一 `RGBA8888` 直通 alpha（非 premul） | 交给 Rune `Pixels`/PNG 更直接；解码/缩放内部仍是 premul |
| 动图合成 | 同一 `SKBitmap` 缓冲区逐帧 `GetPixels(frame)`，依赖 Skia codec 内部合成；一次性 `CopyFrame` 缩放每帧；帧时长/循环/限额逻辑在 `AnimatedImageLoader` / `AnimatedImage` | 显式维护 canvas/work/restore 快照，按 `FrameInfo.disposal_method` 与 `rect` 做 Keep/RestoreBGColor/RestorePrevious 合成；复用同样的限额与时长归一化公式 | 输出帧内容经 ffmpeg 对拍一致；显式状态机便于测试和按需加载优化 |
| 动图方向 | 帧保持原方向，`AnimatedImage.Origin` 由绘制层应用 | 每帧输出前应用 origin 摆正 | 同上 |
| 流读取 | `SKCodec.Create(FileStream)` 正常解析 GIF | skia-safe 0.159 `Codec::from_stream(&mut File)` 对 GIF 解析失败，改用 `from_data_with_decoders` 整文件内存解码 | Phase 1 若文件很大需重新评估流式 API（或先 read 入内存并计入内存预算） |
| WebP | SkiaSharp 原生库包含 WebP，旧版预览支持 GIF/WebP/APNG/AVIF（通过 SkiaSharp codec） | 默认预编译 skia-safe 不含 WebP；0.159 无 webp-decode 预编译包 | Phase 1 需另选 WebP 解码路径并补测试 |
| dHash | `ThumbnailFingerprint.TryCompute`（SkiaSharp） | `fingerprint::try_compute_file`（skia-safe） | 10 个文件 39 行输出完全一致；同一算法、同一 Skia 版本线 |

## 7. 性能与内存实测（release 构建）

机器上同时有其他构建任务运行，绝对耗时仅供参考；`bench` 是进程内循环（已排除进程启动），`peak_working_set` 来自单次 CLI 运行结束时的 `K32GetProcessMemoryInfo` 峰值。

| 场景 | 输出/结果 | 进程内耗时（min/avg/max） | 峰值工作集 |
| --- | --- | --- | --- |
| static `frame_a.png` 240x134（默认 max_edge=4096） | 0.12 MiB RGBA | 0.688 / **0.788** / 0.882 ms（30 次） | 4.7 MiB |
| static `base.jpg` 1600x900 | 5.49 MiB RGBA | 12.30 / **14.25** / 16.59 ms（10 次） | 16.1 MiB |
| static `big.jpg` 6000x4000，max_edge=1024 | 采样 4 → 1024x683，2.67 MiB | 53.6 / 57.8 / 60.0 ms（3 次 CLI decode_ms） | 20.0 MiB |
| static `big.jpg`，max_edge=4096 | 采样 1 → 解码 6000x4000 → 4096x2731，42.7 MiB | 371.7 / **379.6** / 384.1 ms（bench 3 次） | **231.9 MiB** |
| animate `sample.gif` 15 帧 240x180 | 2.47 MiB 帧 | 3.51 / **4.71** / 5.42 ms（20 次） | 8.0 MiB |
| animate `big_edge.gif` 2400x1600×3 帧 → 2048x1365 | 31.99 MiB 帧 | ~208–245 ms（3 次 CLI decode_ms） | 81.8 MiB |
| animate `big_anim.gif` 2048x2048×20 帧 → 1536x1536 | 180.00 MiB 帧 | 1053.0 / **1092.8** / 1132.7 ms（bench 2 次） | 236.4 MiB |
| animate `long.gif` 120x90×320 帧 → 保留 300 帧 | 12.36 MiB 帧 | 21.0 ms（单次 CLI） | 17.5 MiB |
| dhash `frame_a.png` | — | 0.787 / **0.930** / 1.642 ms（30 次） | — |
| dhash `base.jpg` | — | 9.87 / **12.50** / 14.09 ms（10 次） | — |
| dhash `big.jpg` 6000x4000 | — | 185.3 / **188.2** / 192.3 ms（3 次） | — |

dHash 对 `big.jpg` 需要完整解码原图（约 188 ms，主要耗在 Skia 解码 96 MB 位图 + 缩放）；缩略图场景输入本来就是几百像素的缩略图（`frame_a.png` <1 ms）。CLI 进程启动开销明显高于进程内耗时（在小图上 20 次 CLI 平均约 105 ms/次，受本机并行构建负载与大二进制首次加载影响），因此所有解码都应放在后台线程/常驻 worker 中，而不是每次起进程。

## 8. 交给 Rune `Pixels` 的注意事项

- **像素格式**：本 spike 产出 `width*height*4` 的 RGBA8 字节、**直通（unpremultiplied）alpha**、行主序无行填充。接入 Rune `Pixels` 时需确认该版本 `Pixels::with_rgba` / `Pixels::replace` 期望的是直通 alpha 还是预乘 alpha、像素字节序是否 RGBA（不是 BGRA）；若期望预乘，应在解码路径保留 premul 缓冲而不是在这里转 unpremul（本 spike 的 `scale_premul` 已输出 premul，可复用）。
- **所有权与拷贝**：`frames: Vec<RgbaImage>` 每帧持有独立 `Vec<u8>`。若 `Pixels` API 接受切片会再拷贝一份，内存峰值翻倍；优先确认能否移动 `Vec<u8>` / 共享 `Arc<[u8]>` / 复用 `Pixels` 的底层分配，并确保 upload 后及时释放 Rust 侧帧缓冲，避免“256 MiB 帧 + 256 MiB Pixels 副本”同时驻留。
- **预算口径**：旧版的 300 帧 / 256 MiB 预算只算解码后的 RGBA 帧字节，不含 `Pixels` 副本、GPU 纹理/图集缓存、缩略图 LRU。`big_anim.gif` 实测解码帧 180 MiB 时进程峰值已达 236 MiB；加上 Pixels/GPU 上传，300 帧/256 MiB 上限在 UI 侧可能对应约 2 倍内存，需要把 Pixels/纹理计入全局内存预算或降低预览目标尺寸。
- **目标尺寸**：旧版传给 `AnimatedImageLoader`/`SkiaImageLoader` 的 `maxPixels` 是预览面板尺寸（`PreviewViewModel` 传入），不是固定 4096/2048；生产接线应按面板物理像素传更小的上限（例如 1024），既能减少解码耗时（`big_anim.gif` 约 1.1 s 解码主要花在 20 帧 2048x2048 合成 + 缩放 + 拷贝），也能减小单帧 Pixels 上传体积（1536x1536 RGBA = 9.4 MiB/帧）。
- **帧切换与上传**：动图每帧 `Pixels` 上传是整帧替换（如 9.4 MiB/帧 @4fps = 38 MiB/s），应只在后台线程解码完成后通过 `AppHandle::update`/`Live` 更新，不要每帧重建视图；按 `duration_ms` 使用 `tx.wake_after`/`poll` 定时切换；暂停/切走时释放帧与 Pixels。静态大图同理：`max_edge=4096` 的 `big.jpg` 单帧就占 42.7 MiB、解码峰值 232 MiB，应避免在 UI 线程解码。
- **裁剪/缩放放置位置**：zoom/pan 建议用 Rune/Skia 绘制时变换（`Live<f32>`），不要让解码器每次都重新解码原图；注意 42.7 MiB 全尺寸缓冲在 8x 放大时仍足够清晰，无需保留 6000x4000 原尺寸。

## 9. 未验证项

- **WebP / 动图 WebP**：默认 skia-safe 预编译包解码失败（`unsupported or undecodable image`），`webp-decode` 预编译归档 404 且本机无 Skia 源码构建工具链（clang/gn/ninja/cl）；需要另选解码方案并验证（Rune 依赖树中的 `rune-image`/`rune-webp`、`image` crate、libwebp FFI，或 CI 自建 skia-safe 源码版）。
- **APNG / AVIF**：旧版规划提到 GIF/WebP/APNG/AVIF；本 spike 只验证 GIF（skia-safe 0.159 默认解码器列表只有 png/gif/jpeg/bmp/wbmp/ico，PNG codec 是否支持 APNG 多帧、AVIF 需要哪个 feature 均未测试）。
- **独立帧（`required_frame == NO_FRAME`）局部矩形覆盖非透明画布**：当前 Wuffs 解码器在这种情况会先清空整个目标缓冲；本次测试的 `sample/mixed/disp3/disp2` 未触发“画布非空又需要保留”的独立帧情形（`mixed` 与 ffmpeg 一致），复杂 GIF 需补充语料验证，或后续改为只解码并显式按 `rect` 合成。
- **`Codec::from_stream` 的 GIF 问题根因**：只确认换用 `from_data_with_decoders` 可绕过；未定位是 skia-safe `RustStream` 长度 `usize::MAX`、缓冲读取还是 selection policy 导致，也未测大文件整文件读入的内存/耗时。
- **Rune `Pixels` 实际接入**：本 spike 不含 Rune 依赖，格式/所有权/上传帧率/GPU 纹理内存均未在 Rune 中实测。
- **色彩管理**：解码 `ImageInfo` 的 ColorSpace 传 `None`（与旧版 SkiaSharp 默认行为一致），带 ICC Profile 的广色域图片未做色彩空间转换验证。
- **异常/恶意输入**：超大尺寸压缩炸弹（解码前尺寸预检与拒绝策略）、截断 GIF/JPEG、损坏帧、`IncompleteInput` 的部分帧可用性、取消解码（帧间取消检查）未系统测试。
- **Android**：`skia-safe` 在 Android 的构建与预编译二进制可用性未验证（Phase 6 再评估）；dHash/解码纯 Rust 逻辑应可复用。
- 旧版 `SkiaImageLoader`/`AnimatedImageLoader` 的 C# 对照只在临时工程中运行了 `Load` 的尺寸/帧数/方向输出，未逐像素对比旧版动图帧与 Rust 输出（但 Rust 输出已与 ffmpeg 参考逐像素对齐）。
