# Spike：MediaInfo FFI（`mediainfo-ffi`）

- 目录：`spikes/mediainfo-ffi/`（独立 Cargo workspace，edition 2024，依赖 `libloading = "=0.9.1"`）
- 结论：**可行**。用 `libloading` 动态加载 `libmediainfo.dll` 并调用 MediaInfo C API 可以稳定读出视频的分辨率、时长、编码、码率、帧率；字段语义与旧版 `MediaInfoMetadataService` 一致。唯一必须处理的平台坑是 Windows 下 DLL 的依赖搜索路径（见下文）。
- 日期：2026-12-19；环境：Windows x64 MSVC，rustc/cargo 1.100.1，ffmpeg/ffprobe 9.1。

## 1. 使用的 API 与函数清单

旧版通过 NuGet `MediaInfo.Wrapper.Core 26.10.0`（内部加载 `libmediainfo.dll` 26.10）读取；本 spike 直接绑定同一原生库的 C API（`MediaInfoDLL.h`，MediaInfoLib master）：

| C API 函数 | 签名（Windows x64，`wchar_t` = 16 位） | 用途 |
| --- | --- | --- |
| `MediaInfo_New` | `void* MediaInfo_New(void)` | 创建独立手柄（每个文件一个，解析状态互不共享） |
| `MediaInfo_Delete` | `void MediaInfo_Delete(void* handle)` | 销毁手柄；`Drop` 中在 `Close` 之后调用 |
| `MediaInfo_Open` | `size_t MediaInfo_Open(void* handle, const wchar_t* file)` | 打开并解析文件；返回 0 表示无法打开 |
| `MediaInfo_Close` | `void MediaInfo_Close(void* handle)` | 关闭当前文件；释放文件句柄 |
| `MediaInfo_Get` | `const wchar_t* MediaInfo_Get(void* handle, size_t StreamKind, size_t StreamNumber, const wchar_t* Parameter, size_t KindOfInfo, size_t KindOfSearch)` | 按字段名读取单个参数；本 spike 固定 `KindOfSearch = Info_Name(0)`、`KindOfInfo = Info_Text(1)` |
| `MediaInfo_Option` | `const wchar_t* MediaInfo_Option(void* handle, const wchar_t* Parameter, const wchar_t* Value)` | 查询/设置选项。`handle = NULL` 时为静态选项：`Info_Version` 返回 `MediaInfoLib - v26.10`；每个手柄设置了 `ReadByHuman=0`、`Internet=no` |
| `MediaInfo_Inform` | `const wchar_t* MediaInfo_Inform(void* handle, size_t Reserved)` | 返回完整文本报告（`Reserved = 0`），用于核对原始字段 |
| `MediaInfo_State_Get` | `size_t MediaInfo_State_Get(void* handle)` | 解析状态；本 spike 仅作诊断打印 |
| `MediaInfo_Count_Get` | `size_t MediaInfo_Count_Get(void* handle, size_t StreamKind, size_t StreamNumber)` | `StreamNumber = (size_t)-1` 返回该类型流数量 |

枚举取值（实测有效）：

- `StreamKind`：`General = 0`、`Video = 1`、`Audio = 2`、`Text = 3`、`Other = 4`、`Image = 5`、`Menu = 6`。
- `InfoKind`：`Name = 0`、`Text = 1`、`Measure = 2`、`Options = 3`、`Name_Text = 4`、`Measure_Text = 5`、…
- 绑定里用 `unsafe extern "system" fn`；x64 上 `system` 与 C 调用约定相同。返回的 `*const wchar_t` 缓冲区归 MediaInfo 所有、在下一次对同一手柄调用后可能失效，所以必须**立即复制**成 Rust `String`（扫描到 NUL，`String::from_utf16_lossy`）。

`src/mediainfo.rs` 的 RAII 结构：`MediaInfoLib` 持有 `Library` + 函数指针，`MediaInfo<'lib>` 借用库并持有手柄；`Drop` 先 `Close` 再 `Delete`，保证手柄先于 DLL 卸载销毁。

## 2. 关键坑与处理

### 2.1 Windows DLL 依赖搜索路径（必踩）

NuGet 包 `mediainfo.core.native 26.10.0` 的原生库文件名是 **`libmediainfo.dll`**（不是 `MediaInfo.dll`），同级目录还带 `libcurl.dll`、`libcrypto-4-x64.dll`、`libssl-4-x64.dll`、`libssh2.dll`、`brotli*.dll` 等依赖：

- `legacy/wpf/src/FrameShelf.App/bin/Debug/net10.0-windows10.0.19041.0/runtimes/win-x64/native/libmediainfo.dll`
- `C:\Users\chenf\.nuget\packages\mediainfo.core.native\26.10.0\runtimes\win-x64\native\libmediainfo.dll`

`libloading::Library::new(path)` 内部是 `LoadLibraryExW(path, NULL, 0)`。传绝对路径时 Windows 不会在该 DLL 所在目录搜索依赖，实测直接失败：

```text
error: failed to load C:\Users\chenf\.nuget\packages\mediainfo.core.native\26.10.0\runtimes\win-x64\native\libmediainfo.dll: LoadLibraryExW failed
```

用 PowerShell P/Invoke 直接测 `LoadLibraryExW` 的 `GetLastError`：

```text
flags=0    handle=0 err=126          # ERROR_MOD_NOT_FOUND
flags=8    handle=140713487826944 err=0   # LOAD_WITH_ALTERED_SEARCH_PATH
flags=0x1000 handle=140713487826944 err=0
SetDllDirectoryW(dir) 后 flags=0 -> handle=140713487826944 err=203
```

处理：spike 使用

```rust
use libloading::os::windows::{Library as WindowsLibrary, LOAD_WITH_ALTERED_SEARCH_PATH};
let library: libloading::Library =
    unsafe { WindowsLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH)? }.into();
```

这样 `libmediainfo.dll` 所在目录会用于搜索它的同级依赖，不需要复制 DLL 到仓库。正式产品打包时把 DLL 与依赖放到 `dist/FrameShelf/`（与 exe 同目录）同样可行；或启动时 `AddDllDirectory`/`SetDllDirectoryW`。**不要**把 DLL 复制进仓库（本 spike 始终通过 `--dll` 或 `MEDIAINFO_DLL` 传路径）。

### 2.2 宽字符与字符串

- Windows 下 MediaInfo 的 `MediaInfo_Char` 是 `wchar_t`（2 字节 UTF-16）。所有入参用 `OsStr::encode_wide()` 转 `Vec<u16>` 并补 NUL；不要用 `CString`/ANSI UTF-8。中文+空格路径实测正常（见 §4.5）。
- 返回值必须按 NUL 截断后转 UTF-8（`String::from_utf16_lossy`），不能假设返回指针长期有效。

### 2.3 字段名、单位与 `InfoKind` 实测

对 2 秒 1280x720 H.264/AAC mp4 的 `--raw` 探测结果：

```text
  -- raw probes (ReadByHuman=0) --
  General.Duration: Name="Duration" Text="2000" Measure=" ms"
  General.FileSize: Name="FileSize" Text="338907" Measure=" byte"
  General.Size: Name="" Text="" Measure=""
  General.OverallBitRate: Name="OverallBitRate" Text="1355628" Measure=" bps"
  Video.Format: Name="Format" Text="AVC" Measure=""
  Video.Width: Name="Width" Text="1280" Measure=" pixel"
  Video.FrameRate: Name="FrameRate" Text="30.000" Measure=" fps"
  Video.FrameRate_Num: Name="FrameRate_Num" Text="30" Measure=""
  Video.FrameRate_Den: Name="FrameRate_Den" Text="1" Measure=""
  -- raw probes (ReadByHuman=1) --
  General.Duration: Text="2000" Measure=" ms"
  Video.Width: Text="1280" Measure=" pixel"
  Count_Get: general=1 video=1 audio=1 image=0
```

要点：

- 26.x 的文件大小字段名是 **`FileSize`**；旧名 `Size` 通过 `MediaInfo_Get` 返回空字符串（Name 也为空）。`MediaInfo_Get(..., "Size", INFO_TEXT)` 什么都拿不到，必须用 `FileSize`，或在代码里回退到 `std::fs::metadata().len()`（旧版 `ComputeBitrate` 本来就有这个回退）。
- `General.Duration` 的 `Info_Text` 单位是 **毫秒**（`"2000"`）。而 MediaInfo CLI 的 JSON 输出里 `Duration` 是**秒**（`"2.000"`）——两种接口单位不同，做 CLI 兜底时必须换算。
- `Info_Measure`（2）在这些字段上返回的是单位后缀（`" ms"`、`" pixel"`、`" fps"`），不是数值；数值在 `Info_Text` 里。`ReadByHuman` 选项在 `Open` 后修改对这几个字段的 `Text` 输出没有观察到变化（两次都是 `"2000"`）；需要原始数值时直接读 `Info_Text` 并 `trim()`。
- 码率：旧版不是读 `OverallBitRate`，而是用 `FileSize * 8 / DurationSeconds` 并四舍五入（`Math.Round` 默认银行家舍入；Rust 用 `f64::round_ties_even` 复刻）。本样本计算值为 `338907*8/2 = 1355628`，与 `General.OverallBitRate` 文本 `1355628` 和 ffprobe `format.bit_rate=1355628` 一致。视频流自身码率（ffprobe `stream.bit_rate=1213956`）与旧版语义不同，旧版存的是整体码率。
- 帧率：优先 `Video.FrameRate_Num / FrameRate_Den`（两者都 > 0），否则回退 `FrameRate`；过滤 `<= 0` 或 `> 1000`（旧版 `MaxFrameRate = 1000`）。
- `MediaInfo_Open` 对不存在的文件返回 0；此时 `MediaInfo_State_Get` 仍打印 `10000`，**不能**用 `State_Get` 判断打开成功，必须以 `Open` 返回值为准。损坏/非媒体文件（文本内容改名 `.mp4`）`Open` 返回 1，但所有字段为空，对应旧版“写入空元数据行、避免反复打开损坏文件”的语义；不存在文件对应旧版 `VideoDurationReader` 的“直接返回、不写行”。
- JPG 图片：`Count_Get` 为 `general=1 video=0 audio=0 image=1`，MediaInfo 26.10 把静态图放在 **Image 流**（kind=5）而不是 Video 流；Raw 探测 `Image[0]: Format="JPEG" Width="1600" Height="900"`。旧版 `MediaInfoMetadataService.Build` 只读 `VideoStreams[0]`，所以图片走空结果 + `SKCodec`（Skia）读宽高兜底——本 spike 保持同样行为（`base.jpg`/`big.jpg` 输出 `empty_metadata_row: true`）。这也是 `image-preview` spike 需要保留 Skia 读头的原因。

### 2.4 句柄生命周期

- 每个文件 `New → Option → Open → Get* → Close → Delete`，与旧版“每次分析创建并释放 analyzer，不残留状态”一致（`MediaInfoMetadataService.ReadWithMediaInfoAsync`）。
- 手柄不线程安全：后台索引/查重并发读取时应每次新建手柄（或每线程一个），不要跨线程共享。旧版注释也说明原生库在打开文件期间不能被取消打断，只能在调用返回后检查 `CancellationToken`。

## 3. CLI 用法

```powershell
Set-Location D:\project\FrameShelf\spikes\mediainfo-ffi
cargo build --release
$dll = "$env:USERPROFILE\.nuget\packages\mediainfo.core.native\26.10.0\runtimes\win-x64\native\libmediainfo.dll"
.\target\release\mediainfo-ffi.exe --dll $dll --version
.\target\release\mediainfo-ffi.exe --dll $dll <sample.mp4>
.\target\release\mediainfo-ffi.exe --dll $dll --json <sample.mp4>
.\target\release\mediainfo-ffi.exe --dll $dll --raw <sample.mp4>
.\target\release\mediainfo-ffi.exe --dll $dll --inform <sample.mp4>
.\target\release\mediainfo-ffi.exe --dll $dll --bench 50 <sample.mp4>
.\target\release\mediainfo-ffi.exe --dll $dll <missing.mp4> <corrupt.mp4>
# 也支持 $env:MEDIAINFO_DLL = $dll 后省略 --dll
```

`--dll` 指向 legacy 输出里的 `libmediainfo.dll` 同样得到 `MediaInfoLib - v26.10`。

## 4. 实测结果

### 4.1 样本生成（`C:\Users\chenf\AppData\Local\Temp\opencode\frameshelf-spike-media`）

```powershell
ffmpeg -y -f lavfi -i "testsrc2=size=1280x720:rate=30:duration=2" `
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=2" `
  -c:v libx264 -preset medium -b:v 1200k -pix_fmt yuv420p -c:a aac -b:a 128k -shortest sample.mp4
```

生成结果：`sample.mp4` 338,907 字节；另生成了 `sample.gif`（240x180 10fps 1.5s）、`sample.webp`（240x180 10fps 1.2s）、`base.jpg`（1600x900）等供其它测试使用。

### 4.2 `sample.mp4` 实测输出

```text
> target\release\mediainfo-ffi.exe --dll $dll sample.mp4
MediaInfo: MediaInfoLib - v26.10
file: C:\Users\chenf\AppData\Local\Temp\opencode\frameshelf-spike-media\sample.mp4
  open: true  state: 10000  empty_metadata_row: false
  width: 1280
  height: 720
  duration_ms: 2000  duration_s: 2.000
  video_codec: "AVC"
  audio_codec: "AAC"
  bitrate_bps: 1355628
  frame_rate: 30.000000  (num=30, den=1)
  general_format: "MPEG-4"  overall_bitrate_text: "1355628"  size_bytes: 338907
  streams: video=1 audio=1
```

`--json`（同一文件）：

```json
{"file":"C:\\Users\\chenf\\AppData\\Local\\Temp\\opencode\\frameshelf-spike-media\\sample.mp4","open":true,"state":10000,"empty":false,"width":1280,"height":720,"durationMs":2000,"durationSeconds":2,"videoCodec":"AVC","audioCodec":"AAC","bitrateBps":1355628,"frameRate":30,"frameRateNum":30,"frameRateDen":1,"generalFormat":"MPEG-4","sizeBytes":338907,"overallBitRateText":"1355628","videoCount":1,"audioCount":1}
```

### 4.3 与 `ffprobe` 逐项对比

`ffprobe -v error -select_streams v:0 -show_entries stream=width,height,duration,r_frame_rate,avg_frame_rate,bit_rate,codec_name:format=duration,bit_rate,size,format_name -of default=nw=1 sample.mp4` 关键输出：

```text
codec_name=h264
width=1280
height=720
r_frame_rate=30/1
avg_frame_rate=30/1
duration=2.000000
bit_rate=1213956        # 仅视频流码率
format_name=mov,mp4,m4a,3gp,3g2,mj2
duration=2.000000
size=338907
bit_rate=1355628        # 容器整体码率
```

| 项目 | mediainfo-ffi（C API 26.10） | ffprobe 9.1 | 结论 |
| --- | --- | --- | --- |
| 宽 | 1280 | 1280 | 一致 |
| 高 | 720 | 720 | 一致 |
| 时长 | 2000 ms（2.000 s） | format.duration / stream.duration = 2.000000 | 一致 |
| 视频编码 | `AVC` | `h264` | 同一编码，命名风格不同（MediaInfo 用 format 名，ffprobe 用 codec_name） |
| 音频编码 | `AAC` | `aac` | 一致（大小写差异） |
| 码率 | 1355628 bps（FileSize×8/时长 计算；`OverallBitRate` 文本同为 1355628） | format.bit_rate = 1355628（视频流 bit_rate = 1213956） | 与旧版语义/容器整体码率一致；不是视频流码率 |
| 帧率 | 30.000000（30/1） | r_frame_rate = avg_frame_rate = 30/1 | 一致 |
| 容器格式 | `MPEG-4` | `mov,mp4,m4a,3gp,3g2,mj2` | 命名粒度不同；旧版不存该字段 |
| 大小 | 338907 | 338907 | 一致 |

对 2 秒样本另外验证了 `--inform` 能返回完整报告（General/Video/Audio 文本）；`sample.gif`（GIF 240x180 1.5s 10fps）与 `sample.webp`（WebP 240x180 1.2s 10fps）也能读出宽高/时长/`GIF`/`VP8`/帧率，说明 C API 对动态图可用（但旧版 UI 把图片类交给 Skia 解码）。

### 4.4 文件缺失 / 损坏文件

```text
> target\release\mediainfo-ffi.exe --dll $dll does-not-exist.mp4 corrupt.mp4   # corrupt.mp4 内容为 "not a video"
MediaInfo: MediaInfoLib - v26.10
file: C:\Users\chenf\AppData\Local\Temp\opencode\frameshelf-spike-media\does-not-exist.mp4
  open: false  state: 10000  empty_metadata_row: false
  (no usable metadata)
file: C:\Users\chenf\AppData\Local\Temp\opencode\frameshelf-spike-media\corrupt.mp4
  open: true  state: 10000  empty_metadata_row: true
  (no usable metadata)
```

结论：文件缺失 → `Open` 返回 0，字段全空，进程不崩溃、不弹窗；调用方按旧版 `VideoDurationReader` 语义跳过写库（等文件恢复后再分析）。文件存在但无法解析 → `Open` 返回 1、无字段 → 写空元数据行，避免反复打开损坏文件。两者行为与旧版一致。

### 4.5 中文/空格路径与 legacy DLL

```text
> target\release\mediainfo-ffi.exe --dll $dll --json "测试视频 样本.mp4" missing.mp4
{"file":"...\\测试视频 样本.mp4","open":true,...,"width":1280,"height":720,...}
{"file":"...\\missing.mp4","open":false,"state":10000,"empty":false,...,"width":null,...}
```

UTF-16 宽字符路径（中文+空格）读取正常；用 legacy 输出目录里的 `runtimes\win-x64\native\libmediainfo.dll` 加载也得到 `MediaInfoLib - v26.10`。JPG 输出：

```text
> target\release\mediainfo-ffi.exe --dll $dll base.jpg big.jpg
  base.jpg: open: true  state: 10000  empty_metadata_row: true  (no usable metadata)
  big.jpg:  open: true  state: 10000  empty_metadata_row: true  (no usable metadata)
```

（`--raw` 下 `Image[0]` 能读出 `JPEG 1600x900`，但旧版语义只读 Video 流，因此图片宽高由 Skia 兜底。）

### 4.6 性能量级

- 进程内 FFI（同一库、同一文件，反复 `New → Option → Open → Get* → Drop` 50 次）：

```text
> target\release\mediainfo-ffi.exe --dll $dll --bench 50 sample.mp4
bench: 50 iterations on C:\Users\chenf\AppData\Local\Temp\opencode\frameshelf-spike-media\sample.mp4: total 154.68 ms, avg 3.094 ms/iteration (opened 50)
```

  即 2 秒 720p mp4 每次完整打开+读取约 **3.1 ms**（不含磁盘缓存冷启动/大文件）。
- 完整 CLI 进程启动（20 次取平均，含进程创建 + DLL 加载 + 打开）：`20 runs total ms: 486.06  avg ms: 24.30`。

### 4.7 MediaInfo CLI 兜底实测

本机 PATH 中有独立安装的 MediaInfo CLI：`C:\Users\chenf\AppData\Local\Programs\MediaInfo\MediaInfo.exe`（`MediaInfoLib - v26.12`，单文件 11.7 MB，同目录无 `libmediainfo.dll`）。运行：

```powershell
MediaInfo.exe --Output=JSON sample.mp4
```

解析 JSON 后的相关字段：

```text
General.Format=MP4 Duration=2.000 Size=338907 OverallBitRate=1355628
Video.Format=AVC Width=1280 Height=720 FrameRate=30.000 FrameRate_Num=30 FrameRate_Den=1 BitRate=1200000
Audio.Format=AAC BitRate=125676
```

CLI 单次调用计时（`Measure-Command`）：**26.75 ms**。

**CLI 兜底可行性判断：可行，但只建议作为 DLL 加载失败时的降级路径 / 诊断工具，不建议作为主路径。**

- 优点：单个 exe 自包含，无需处理 `libmediainfo.dll` 依赖搜索；`--Output=JSON` 字段齐全（`Format`/`Duration`/`Width`/`Height`/`FrameRate`/`FrameRate_Num`/`FrameRate_Den`/`FileSize`/`OverallBitRate`/各流 `Format`），与 C API 同源。
- 代价与坑：
  - 每个文件一次进程创建，约 27 ms（样本文件；大文件/机械硬盘更慢），后台索引批次 24 个文件时累积明显；FFI 进程内约 3 ms/文件。
  - CLI `Duration` 单位是秒（`"2.000"`），C API 是毫秒（`"2000"`），换算和容错（空字符串/`"2.000"`）需单独处理。
  - JSON 结构为 `media.track[]` 数组，需按 `@type` 选 `General`/`Video`/`Audio` 首项；输出依赖 CLI 版本（本机 26.12 与随包 DLL 26.10 不同），解析必须宽松。
  - 需要定位/配置 `MediaInfo.exe` 路径（不要把 PATH 当唯一来源）；编码/本地化输出可能受环境影响，建议强制 `--Output=JSON` 和固定语言/无配置加载（如 CLI 支持的 `--Language=` 等参数，本 spike 未验证）。
  - 若用 CLI，取消正在运行的解析需要杀子进程；C API 本身也不能中途取消（旧版同样在返回后检查取消标记）。
  - 打包体积：CLI exe 约 11.7 MB，而 `libmediainfo.dll` + 依赖 DLL 已随 NuGet 分发，体量需在打包阶段一并评估。

## 5. 与旧 C# 实现的差异

| 方面 | 旧 C#（`MediaInfoMetadataService` + `MediaInfo.Wrapper.Core 26.10`） | 本 spike（直接 C API） |
| --- | --- | --- |
| 调用层 | 托管包装器 `ValidatingAnalyzer(MediaInfoAnalyzer.CreateDefault())`，每次调用创建/释放 | `MediaInfo_New/Delete` 每次新建，`Option`/`Open`/`Get`/`Close` 直接调用 |
| 字段映射 | General.Duration、Video[0] Width/Height/Format、Audio[0] Format；码率 `size*8/duration` 四舍五入（默认银行家舍入）；帧率优先 `FrameRate_Num/FrameRate_Den` 并限制 ≤1000 | 相同；码率用 `round_ties_even` 复刻；文件大小优先 `FileSize` 再回退 `FileSystem` 长度（旧包装器 `General.Size` 可能已把 `FileSize` 映射为 `Size`，本 spike 实测 C API 需读 `FileSize`） |
| 图片兜底 | `kind == Image` 且宽高缺失时用 `SKCodec.Create` 读宽高 | spike 1 未接 Skia；实测 MediaInfo 对 JPG 走 Image 流（0 个 Video 流），返回空元数据，与旧版走 Skia 兜底的前提一致 |
| 取消 | 原生调用返回后检查 `CancellationToken` | 同步阻塞调用，无取消；接入后台索引时同样只能在调用间检查取消并延后播放占用 |
| 包装器默认选项 | `CreateDefault()` 内部策略（解析速度、校验策略、进度回调）未在本 spike 复现 | 只设了 `ReadByHuman=0`、`Internet=no`；对样本文件的输出字段与预期一致，但未逐项核对包装器内部选项 |
| DLL 加载 | .NET 按 RID 解析 `runtimes/win-x64/native` | 需显式 `LOAD_WITH_ALTERED_SEARCH_PATH`（或设置 DLL 搜索目录） |

## 6. 未验证项

- 与旧版托管包装器在同一进程内逐字段对比（本 spike 只对照源码语义和 ffprobe，未运行 WPF 侧的 `MediaInfoMetadataService`；`MediaInfo.Wrapper.Core` 的 `CreateDefault` 选项未反编译核对）。
- 更多容器/编码（MKV、HEVC、VFR、AVI、MPEG-TS、损坏截断文件）及超大视频的解析耗时/内存。
- 长路径（`\\?\`）、UNC 路径、只读/被占用文件的 `Open` 行为。
- 通过 C API 的 `MediaInfo_Option("Inform", "JSON")` + `Inform` 直接拿 JSON（替代逐字段 `Get`）的正确性与性能；以及 `Open_Buffer_*` 内存解析接口（适合未来 Android/远程流）。
- MediaInfo CLI 兜底的取消、超时、无 PATH 环境的显式路径策略、本地化选项与不同版本 JSON 差异。
- MediaInfo 原生库在 Android 上的构建/替换方案（Phase 6 再评估）；许可证（MediaInfoLib 为 BSD-style，`licenses/` 与第三方声明需登记）。
