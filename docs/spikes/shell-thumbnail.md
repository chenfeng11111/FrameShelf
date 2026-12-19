# Shell 缩略图 Spike 结论（shell-thumbnail）

## 结论摘要

- **可行**：Rust（`windows = "=0.101.0"`）可以在专用 STA 线程上通过
  `SHCreateItemFromParsingName` + `IShellItemImageFactory::GetImage`（`SIIGBF_THUMBNAILONLY`）
  为 JPG / PNG / MP4 生成缩略图，读回 `HBITMAP` 为 RGBA 并写出 PNG；非 ASCII 路径正常。
- **失败与「无缩略图」可以区分**：不存在的路径在 `SHCreateItemFromParsingName` 就失败
  （`0x80070002 ERROR_FILE_NOT_FOUND`，退出码 1）；Shell 接受但无缩略图的类型（`.txt`、未知扩展名、
  0 字节 `.jpg`）由 `GetImage` 返回 `0x8004B200 WTS_E_FAILEDEXTRACTION`（退出码 2），但它的
  `FormatMessageW` 文本为空，必须自己按错误码命名。
- **必须在 UI 线程之外调用**：`GetImage` 是同步阻塞调用。实测在主消息循环线程直接连续调用 20 次时，
  跨线程 `SendMessageTimeoutW(WM_NULL)` 探测的最大延迟 ≈ 整批阻塞时间（558–686 ms）；
  放到专用 STA 工作线程后，探测最大延迟降到 17–39 ms（中位数 0.9–2.9 ms），不再随 252–525 ms 的
  取图耗时一起冻结。
- **Alpha 实测为直通（非预乘）**：半透明 PNG（源像素 RGBA = 100,150,200,128）的原始 HBITMAP
  中心像素为 BGRA = 200,150,100,128，原样输出后 PNG 中心像素与源完全一致（A=128,R=100,G=150,B=200）。
  **不能做反预乘**；只有「所有像素 alpha 全为 0」时才需要强制成不透明（本机未触发该防御分支）。
- 单次耗时（debug 构建，含一次性 STA 线程的 `CoUninitialize`）：首次某路径取图 `GetImage`
  约 15–380 ms（冷缓存），进程内重复调用约 19–25 ms（偏暖）；PNG 编码是 debug 下的大头
  （137–157 ms）。Phase 1 应沿用旧版的**常驻单个 STA 工作线程 + 队列**，而不是每次新建 STA 线程。

## 环境

- Windows 11 25H2（注册表 ProductName 显示 Windows 10 Home China），OS Build 26200.9711，x64
- `rustc 1.100.1 (20ddd0173 2026-11-25)` / `cargo 1.100.1`，host `x86_64-pc-windows-msvc`
- `windows = 0.101.0`，`png = 0.18.1`；`ffmpeg 9.1-full_build`（仅用于生成测试素材）
- 所有素材与输出位于 `C:\Users\chenf\AppData\Local\Temp\opencode\spikes-media\` 与 `spikes-out\`，未进仓库

## Demo 与用法

- 路径：`spikes/shell-thumbnail/`（独立 Cargo workspace，`[workspace]` 为空表，edition 2024，依赖版本写死）
- 文件：`Cargo.toml`、`src/main.rs`、`README.md`

```powershell
cd spikes\shell-thumbnail
cargo run -- <input> <output.png> [--size 480] [--timeout-ms 30000] [--allow-bigger]
cargo run -- ui-check <input> [--size 480] [--iterations 20]
cargo run -- --help
```

退出码：`0` 成功；`1` 失败（路径被拒绝、COM/GDI/PNG 错误、未归类 HRESULT）；`2` 无缩略图；`3` 超时；`4` 用法错误。

## 使用的 API 与线程模型

| 步骤 | API |
| --- | --- |
| 线程 COM 初始化 | `CoInitializeEx(None, COINIT_APARTMENTTHREADED)` / `CoUninitialize()` |
| 创建 Shell item | `SHCreateItemFromParsingName::<IShellItemImageFactory>(PCWSTR, None)`（IID `bcc18b79-ba16-442f-80c4-8a59c30c463b`） |
| 取缩略图 | `IShellItemImageFactory::GetImage(SIZE{cx, cy}, SIIGBF_THUMBNAILONLY)`（可选 `| SIIGBF_BIGGERSIZEOK`） |
| 读回位图 | `GetObjectW(BITMAP)`、`GetDC(None)`、`GetDIBits`（`biHeight = -height`、32bpp、`BI_RGB`、`DIB_RGB_COLORS`）、`ReleaseDC` |
| 释放 | `DeleteObject(HBITMAP)`（RAII guard，所有 `GetImage` 成功后的路径都会释放） |
| 写文件 | `png::Encoder`（RGBA 8-bit），`BufWriter<File>` |

线程模型（`src/main.rs` 的 `on_sta_thread`）：

1. 调用线程（CLI 主线程）用 `std::thread::Builder::new().spawn` 创建一个专用线程，命名 `FrameShelf.ShellThumbnails.STA`。
2. 该线程先 `CoInitializeEx(None, COINIT_APARTMENTTHREADED)`（`S_OK`/`S_FALSE` 都算成功），执行提取 job，
   最后只在初始化成功时调用 `CoUninitialize()`。
3. 调用线程用 `mpsc::Receiver::recv_timeout(timeout)` 等待结果（默认 30 s，与旧 C# 一致）；超时打印
   `status: timeout` 并返回退出码 3。`GetImage` 没有取消机制，超时后工作线程仍阻塞在 Shell 里，
   CLI 进程随即退出把它带走；在常驻进程里该线程会一直被占住（旧 C# 实现同样无法中断已发出的请求）。

与旧 C# 的线程差异：旧版 `ShellThumbnailGenerator` 在构造时启动 **1 个常驻 STA 线程**，用
`BlockingCollection` 串行处理所有请求，单个请求用 `Task.WaitAsync(30s)` 做调用方超时；本 spike 的 CLI
每次只取一张图，因此直接为这一次调用新建专用 STA 线程（`worker_total` 里包含约 25–50 ms 的
`CoUninitialize` 开销，例如 semi2.png：com_init 2.4 + get_image 37.8 + read 1.6 ≈ 41.8 ms，
而 worker_total 79.4 ms）。**Phase 1 应迁移旧版的常驻单 STA 线程 + 队列模型。**

## 关键坑与实测证据

### 1. 为什么必须在 UI 线程之外调用（`ui-check` 实测）

`ui-check` 在主线程创建一个 message-only 隐藏窗口并持续 `PeekMessageW`/`TranslateMessage`/`DispatchMessageW`
（模拟 UI 线程）；看门狗线程每 ~5 ms 用 `SendMessageTimeoutW(hwnd, WM_NULL, SMTO_ABORTIFHUNG, 1000ms)`
探测主线程响应延迟。两个阶段各连续调用 20 次 `GetImage`（每次含 `SHCreateItemFromParsingName`）：

| 输入 | 阶段 A：主 UI 线程直接调用（阻塞总时长） | 阶段 A 探测中位/最大 | 阶段 B：专用 STA 工作线程（阻塞总时长） | 阶段 B 探测中位/最大 |
| --- | --- | --- | --- | --- |
| `sample.mp4` | 559.8 ms | 4.9 / **557.8 ms** | 251.5 ms | 0.9 / 32.4 ms |
| `sample.jpg` | 687.6 ms | 0.6 / **685.6 ms** | 524.8 ms | 0.9 / 19.1 ms |
| `sample.png` | 661.3 ms | 1.1 / **657.3 ms** | 269.3 ms | 1.5 / 17.1 ms |
| `sample.mp4`（再次） | 618.0 ms | 1.1 / **614.0 ms** | 409.9 ms | 2.9 / 39.0 ms |

- 阶段 A 的探测最大延迟 ≈ 整批阻塞时长，说明消息泵在 `GetImage` 期间完全不处理消息（UI 冻结）。
- 阶段 B 的取图本身仍耗时 252–525 ms，但探测最大延迟只有 17–39 ms（demo 等待循环里
  `recv_timeout(2 ms)` 的定时器粒度与调度噪声），中位数 < 3 ms；没有任何探测超时。
- 结论：**`GetImage` 是同步调用，不能放在 UI/消息泵线程上**；必须使用专用 STA 工作线程，结果再回传 UI。
- 方法学修正记录：最初把探测超时设为 100 ms，且在 `finish()` 里停止泵消息后才等看门狗退出，
  导致会话末尾在途的探测被误记为超时（1007 ms）；改为 `finish()` 期间继续泵消息并把探测超时设
  为 1000 ms 后，数据稳定如上表。

### 2. DPI

- 整个调用不涉及 HWND、屏幕 DC 或 DPI 感知上下文；`GetImage` 的 `SIZE{cx, cy}` 就是物理像素的包围盒，
  不存在窗口 DPI 虚拟化。
- 实测输出尺寸由 Shell 实际返回的 `HBITMAP` 决定（通过 `GetObjectW` 读取，不是假设等于请求值）：
  - `sample.jpg` 1600×1200（4:3）→ 请求 480 → **480×360**
  - `sample.mp4` 1280×720（16:9）→ 请求 480 → **480×270**
  - `sample.png` 640×360 → 请求 480 → **480×270**
  - `semi2.png` 128×128 → 请求 480 → **128×128**（默认不放大，未加 `SIIGBF_SCALEUP`）
  - 目录 `spikes-media` → 请求 480 → **256×256**（Shell 的文件夹图标式图像）
  - 请求 256 + `--allow-bigger`（`flags=0x09`）→ `sample.jpg` 返回 **256×192**
- 未在 125%/150%/200% 显示缩放下单独验证（本调用与 DPI 无关，但属未验证项）。

### 3. HBITMAP / DIBSection 读取

- `GetImage` 返回的句柄可能是 DDB 也可能是 DIB section；统一用 `GetDC(None)` + `GetDIBits` 请求
  **top-down 32bpp BGRA** 最省事：`biHeight = -height` 避免上下翻转，`biBitCount = 32`、`biCompression = BI_RGB`。
- 先 `GetObjectW(HGDIOBJ, sizeof(BITMAP), &bm)` 取实际宽高和 `bmBitsPixel`（本机所有缩略图均为 32bpp），
  再按实际宽高分配 `(w*h*4)` 缓冲；`GetDIBits` 返回的扫描线数必须等于高度。
- 内存布局是 BGRA（小端 0xAARRGGBB 的 `COLORREF` 风格），逐像素交换 B/R 得到 RGBA。
- `GetDC(None)` 返回的 HDC 必须 `ReleaseDC(None, hdc)`；`HBITMAP` 必须 `DeleteObject`。
- 不要把 `bm.bmBits` 直接当像素指针（DDB 没有像素指针；DIB section 的格式/stride 也不保证），走 `GetDIBits` 最稳。

### 4. Alpha（最容易写错的地方）

- **实测 Shell 返回的是直通 alpha，不是预乘 alpha**：
  - 源 `semi2.png`：128×128，源像素 (R,G,B,A) = (100,150,200,128)。
    输出摘要：`alpha: zero=0 full=0 partial=16384 partial_rgb_over_alpha=16384`（16384 个半透明像素的
    颜色通道都大于 alpha，预乘数据不可能出现），原始 HBITMAP 中心 `raw_bgra=[200,150,100,128]`，
    输出 PNG 中心 `rgba=[100,150,200,128]`；用 `System.Drawing.Bitmap` 重新打开输出 PNG 得到
    `(A,R,G,B)=(128,100,150,200)`，与源完全一致。
  - 源 `semi.png`（RGBA 255,0,0,127）同样返回直通值 `raw_bgra=[0,0,255,127]`。
  - 不透明 JPG/MP4 缩略图：`alpha: zero=0 full=172800 partial=0`（全 255）。
  - 目录图标（256×256）：`zero=29412 full=34423 partial=1701 partial_rgb_over_alpha=97`，同样符合直通 alpha。
- 最初实现按"Shell 返回预乘 alpha"的常见假设做了反预乘，结果把 `semi2.png` 的 `(100,150,200,128)`
  改成了 `(199,255,255,128)`；发现后改为**原样保留通道**，并加入 `partial_rgb_over_alpha` 计数作为证据。
- 防御分支：当 `source_bpp <= 24` 或**所有像素 alpha == 0** 时，把 alpha 全部置为 255（很多缩略图源不写 alpha 字节）。
  本机实测没有出现全 0 alpha 的 32bpp 位图，该分支未被实际触发（见未验证项）。
- 若未来接入的第三方/系统解码器返回预乘位图，需要按 handler 验证或用 `partial_rgb_over_alpha` 之类的启发式判断；
  目前没有证据支持统一反预乘。

### 5. 失败 vs 无缩略图（错误码实测）

| 输入 | 阶段 | HRESULT | 判定 | 退出码 |
| --- | --- | --- | --- | --- |
| `missing.jpg`（不存在） | `SHCreateItemFromParsingName` | `0x80070002 ERROR_FILE_NOT_FOUND (HRESULT_FROM_WIN32(2)): 系统找不到指定的文件。` | failure | 1 |
| `plain.txt`（纯文本） | `GetImage(SIIGBF_THUMBNAILONLY)` | `0x8004B200 WTS_E_FAILEDEXTRACTION` | no-thumbnail | 2 |
| `blob.unknownext`（未知扩展名） | 同上 | `0x8004B200 WTS_E_FAILEDEXTRACTION` | no-thumbnail | 2 |
| `empty.jpg`（0 字节 .jpg） | 同上 | `0x8004B200 WTS_E_FAILEDEXTRACTION` | no-thumbnail | 2 |
| 目录 `spikes-media` | — | `S_OK` | **ok**（返回 256×256 图标式位图） | 0 |
| 超时测试 `--timeout-ms 1` | 调用方等待 | — | timeout（waited 4.9 ms） | 3 |

- `0x8004B200` 是 Windows SDK 里的 `WTS_E_FAILEDEXTRACTION`（缩略图缓存/提取失败），
  `FormatMessageW` 对它没有文本（`windows-core` 的 `Error::message()` 返回空串），所以 CLI 内置了名称表：
  `0x8004B200`–`0x8004B207`（`WTS_E_FAILEDEXTRACTION`、`WTS_E_EXTRACTIONTIMEDOUT`、`WTS_E_SURROGATEUNAVAILABLE`、
  `WTS_E_FASTEXTRACTIONNOTSUPPORTED`、`WTS_E_DATAFILEUNAVAILABLE`、`WTS_E_EXTRACTIONPENDING`、
  `WTS_E_EXTRACTIONBLOCKED`、`WTS_E_NOSTORAGEPROVIDERTHUMBNAILHANDLER`）。
- 分类规则（`is_no_thumbnail_hresult`）：`SHCreateItemFromParsingName` 失败 → **failure**；
  `GetImage` 返回上述 `WTS_E_*` 或 `E_FAIL` / `HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)` /
  `ERROR_NOT_SUPPORTED` / `E_NOTIMPL` → **no-thumbnail**；其他 HRESULT → **failure**（保留原始 HRESULT）。
- 注意 `SIIGBF_THUMBNAILONLY` 对目录仍会返回图标式位图（256×256，带 alpha）；这不是"无缩略图"，
  也没有被自动过滤。若需要旧版"正方形即视为图标并回退"的语义，需要在 Phase 1 复刻旧版的两遍策略。

### 6. 超时

- 默认 30 s，与旧 C# 的 `Timeout = TimeSpan.FromSeconds(30)` 一致。
- 用 `--timeout-ms 1` 验证超时路径：立即返回 `status: timeout`、退出码 3；工作线程在进程退出时被终止。
- 没有验证真实挂死的缩略图处理器（无法构造），也没有验证 30 s 边界本身。

## 实测结果（命令 + 输出摘要）

以下命令在 `spikes/shell-thumbnail` 下运行；为简洁直接调用构建出的
`target\debug\spike-shell-thumbnail.exe`（`cargo run -- ...` 等价，但会多一层 cargo 输出）。
`timings_ms` 含义：`com_init` = `CoInitializeEx`；`get_image` = `GetImage`；`readbitmap` = `GetObjectW`+`GetDIBits`+像素转换；
`worker_total` = 工作线程从开始到 `CoUninitialize` 返回；`wall_until_worker` = 调用方从发起到收到结果；
`png_write` = PNG 编码写盘；`total` = 进程内总耗时（debug 构建）。

### 冷/暖取图耗时

| 输入 | 结果位图 | 首次 `get_image` | 进程内重复（3 次）`get_image` | 首次 `total` | 重复 `total` |
| --- | --- | --- | --- | --- | --- |
| `sample.jpg` | 480×360，不透明 | 78.1 ms | 22.0 / 22.7 / 22.5 ms | 234.1 ms | 251.0 / 262.5 / 253.4 ms |
| `sample.mp4`（H.264） | 480×270，不透明 | 207.0 ms | 25.2 / 18.6 / 25.0 ms | 334.6 ms | 231.6 / 219.6 / 235.2 ms |
| `sample.png` | 480×270，不透明 | 35.7 ms | 15.4 ms | 151.8 ms | 169.7 ms |
| `测试 视频.mp4`（非 ASCII 路径） | 480×270，不透明 | 380.0 ms | — | 562.2 ms | — |

- "首次"是每个文件第一次被请求（Shell 缩略图缓存未命中）；"重复"仍包含新进程的
  COM/STA 初始化与 PNG 编码。debug 构建下 PNG 编码 68–157 ms，是重复调用 `total` 的主要部分；
  Phase 1 若保留 JPEG 输出或 release 构建应重新测量。
- `semi2.png` 最终一次完整输出：

```text
status: ok
input: C:\Users\chenf\AppData\Local\Temp\opencode\spikes-media\semi2.png
output: C:\Users\chenf\AppData\Local\Temp\opencode\spikes-out\semi2.png.png
requested_size: 480x480
flags: SIIGBF(8) (raw=0x08)
bitmap: 128x128 source_bpp=32
alpha: zero=0 full=0 partial=16384 partial_rgb_over_alpha=16384 -> kept as straight alpha (channels copied as-is, not premultiplied)
center_pixel: raw_bgra=[200, 150, 100, 128] rgba=[100, 150, 200, 128]
timings_ms: com_init=2.442 get_image=37.760 readbitmap=1.632 worker_total=79.446 wall_until_worker=79.529 png_write=4.213 total=83.812
png: 128x128 bytes=375
```

- `plain.txt` 输出：

```text
status: no-thumbnail
input: C:\Users\chenf\AppData\Local\Temp\opencode\spikes-media\plain.txt
stage: GetImage(SIIGBF_THUMBNAILONLY)
hresult: 0x8004B200 WTS_E_FAILEDEXTRACTION
message: Shell has no thumbnail for this item (0x8004B200 WTS_E_FAILEDEXTRACTION)
timings_ms: com_init=2.355 get_image=53.656 worker_total=97.073 wall_until_worker=97.104
```

- `missing.jpg` 输出：

```text
status: failure
input: C:\Users\chenf\AppData\Local\Temp\opencode\spikes-media\missing.jpg
stage: SHCreateItemFromParsingName
hresult: 0x80070002 ERROR_FILE_NOT_FOUND (HRESULT_FROM_WIN32(2)): 系统找不到指定的文件。
message: Shell rejected the path (missing file, bad syntax or no shell item): 系统找不到指定的文件。
timings_ms: com_init=2.428 get_image=-1.000 worker_total=19.881 wall_until_worker=19.969
```

- `--allow-bigger --size 256 sample.jpg`：`flags: SIIGBF(9) (raw=0x09)`，`bitmap: 256x192`，
  `get_image=27.840`，`total=138.649`，退出码 0。
- `--timeout-ms 1 sample.mp4`：`status: timeout`，`detail: no result from the STA worker within 1 ms (waited 4.9 ms)`，退出码 3。
- 输出 PNG 用 `System.Drawing.Bitmap` 验证可正常打开：`sample.mp4.png` 480×270 32bpp ARGB、
  `sample.jpg.png` 480×360、`dir.png` 256×256、`semi2.png.png` 128×128（中心像素与源一致）。

## 与旧 C# 实现的差异

旧实现：`legacy/wpf/src/FrameShelf.App/Services/ShellThumbnailGenerator.cs`。

| 方面 | 旧 C#（WPF） | 本 spike |
| --- | --- | --- |
| STA 线程 | 构造时启动 1 个常驻 STA 后台线程 + `BlockingCollection<ShellRequest>` 串行处理 | 每次调用新建 1 个专用 STA 线程（`worker_total` 含 `CoUninitialize` 开销）；Phase 1 应恢复常驻单线程 + 队列 |
| 调用方式 | `SHCreateItemFromParsingName` P/Invoke + `IShellItemImageFactory.GetImage` | 相同 API，改用 `windows` crate 的 COM 绑定（`windows-core` `Result`/`HRESULT`） |
| 标志 | 两遍：先 `BIGGERSIZEOK \| THUMBNAILONLY`（只用缓存），失败再 `BIGGERSIZEOK` 并用 `IsIcon`（宽==高）判断是否图标、是则放弃 | 单遍 `THUMBNAILONLY`（可选 `--allow-bigger`）；没有 `IsIcon` 回退，目录会得到 256×256 图标式 PNG；不支持的类型直接得到 `WTS_E_FAILEDEXTRACTION` |
| 尺寸 | 请求 480×480；`LimitSize` 把超过 480 的结果再缩到 ≤480（不放大），并且 JPEG 无 alpha | 请求 480×480；直接用 `GetObjectW` 的实际尺寸，不再二次缩放；输出 RGBA PNG |
| 像素读取 | `Imaging.CreateBitmapSourceFromHBitmap` 交给 WPF/WIC（`BitmapSource`，96 DPI），之后 `DeleteObject` | 自己 `GetObjectW` + `GetDIBits`（top-down 32bpp BGRA）+ 手写 BGRA→RGBA；alpha 原样保留，全 0 时才强制不透明 |
| 输出格式 | `JpegBitmapEncoder`，QualityLevel=85，写 `.jpg`（丢弃 alpha） | `png` crate 写 8-bit RGBA PNG（保留 alpha，体积更大、编码更慢） |
| 超时/取消 | 每个请求 30 s `WaitAsync`；取消/超时后工作线程跳过写文件；线程常驻可继续处理后续请求 | 调用方 `recv_timeout(30s)`；超时后线程仍阻塞在 `GetImage`，进程退出时回收；无跨请求取消语义 |
| 错误语义 | 所有异常吞掉返回 `false`，调用方再走 ffmpeg/Skia 兜底 | 区分 failure（退出码 1，带 stage + HRESULT）与 no-thumbnail（退出码 2，带 `WTS_E_*`），便于上层决策 |

## 未验证项

- **全 0 alpha 的 32bpp 位图**：代码里有"全 0 → 视为不透明"的防御分支，但本机 JPG/PNG/MP4/目录图标
  都没有触发（不透明图像 alpha 实测全 255），该分支未验证。
- **预乘 alpha 的处理器**：只验证了本机 PNG/JPEG/MP4/目录图标；HEIC/RAW/PDF/Office、云盘占位文件、
  第三方缩略图提供程序可能返回预乘或其他 alpha 约定，未验证。
- **真实超时/挂死**：只验证了 1 ms 立即超时；没有构造会挂住 30 s 的缩略图处理器，也没有验证超时后
  常驻进程里线程泄漏的处理策略。
- **DPI 缩放**：未在 125%/150%/200% 显示缩放下单独测试；按 API 设计请求值是物理像素，但未实测跨 DPI 监视器。
- **其他 `SIIGBF` 标志**：`SCALEUP`、`WIDETHUMBNAILS`、`CROPTOSQUARE`、`INCACHEONLY`、`MEMORYONLY` 未测试；
  `BIGGERSIZEOK` 只测了 JPG 请求 256 一个用例。
- **多请求并发/队列行为**：spike 一次只处理一个请求，没有验证单 STA 线程上排队、取消、积压时延。
- **非文件系统 Shell item**：虚拟文件夹、手机/MTP、网络共享、OneDrive 占位符等未测试。
- **更多视频编码**：只测了 ffmpeg 生成的 H.264 yuv420p MP4（2 秒）；HEVC/AV1/ProRes/无缩略图处理器的
  视频未测试。
- **JPEG 输出 / release 构建性能**：spike 输出 PNG 且只跑了 debug 构建；旧版 JPEG q85 的耗时与画质未对比。
