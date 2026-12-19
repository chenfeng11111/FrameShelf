# image-preview spike

Phase 0 技术验证：`skia-safe` 静态图降采样/EXIF 方向校正、GIF/WebP 动图逐帧解码与 disposal 合成、dHash 画面指纹（复刻旧版 `ThumbnailFingerprint.cs`）。

独立 Cargo workspace（不加入根 workspace），edition 2024，依赖固定版本：

- `skia-safe = "=0.159.0"`（当前最新稳定版，默认 features）
- `png = "=0.18.1"`（把 RGBA8 输出写成 PNG）

可选 feature `webp` 会开启 `skia-safe/webp-decode`，但 0.159.0 没有对应
`webp-decode` feature key 的 Windows MSVC 预编译 Skia 二进制，需要本机从源码构建
Skia（本 spike 未执行）；默认构建不包含 WebP 解码器。

## 用法

```powershell
# 编码信息 / EXIF 方向 / 帧元数据
cargo run --release -- info <file>

# 静态图：按长边上限降采样解码 + EXIF 方向校正，输出直通 alpha 的 RGBA8 PNG
cargo run --release -- static <file> --out <out.png> [--max-edge 4096]

# dHash：单文件输出指纹；多文件额外输出两两汉明距离、相似度百分比、是否相似
cargo run --release -- dhash <a> <b> [--more...]

# 动图：按 disposal 合成完整帧；可选把每帧写成 PNG
cargo run --release -- animate <file> [--out-dir <dir>] [--max-edge 2048]

# 逐像素比较两张图片（透明像素视为相等），用于和 ffmpeg 解码参考帧对拍
cargo run --release -- diff <a.png> <b.png> [--tolerance 0]

# 进程内基准：dHash / 静态解码 / 动图解码各跑 N 次
cargo run --release -- bench <file> [--iters 10]

cargo run --release -- --help
```

说明：`skia-safe 0.159.0` 在本机（Windows MSVC）没有 `webp-decode` feature key 的预编译
Skia 二进制；默认构建只包含 PNG/JPEG/GIF/BMP/WBMP/ICO 解码器，WebP 输入会报
`unsupported or undecodable image`。可选 feature `webp`（需自行从源码构建 Skia）本次未验证。
```

## 源码

- `src/rgba.rs`：RGBA 类型、premul↔unpremul、EXIF 方向变换（8 种 orientation）、Skia 线性缩放、PNG 写出。
- `src/static_image.rs`：静态图解码（codec 采样 + 长边限制 + 方向校正）。
- `src/animated.rs`：动图逐帧解码、显式 disposal 状态机、300 帧 / 256 MB / 长边 2048 限额策略。
- `src/fingerprint.rs`：旧版 dHash 算法复刻。
- `src/codecs.rs`：Skia 解码器注册表（PNG/GIF/JPEG/BMP/WBMP/ICO/WebP）。
- `src/mem.rs`：通过 `K32GetProcessMemoryInfo` 读取进程工作集/峰值用于记录内存量级。

结论与实测记录见 `docs/spikes/image-preview.md`。
