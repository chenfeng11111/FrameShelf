# spike-shell-thumbnail

Phase 0 技术验证：用 Rust + `windows` crate 在**专用 STA 线程**上调用 Windows Shell 的
`IShellItemImageFactory::GetImage`（`SIIGBF_THUMBNAILONLY`）获取缩略图，把 `HBITMAP` 读回
RGBA 像素并写成 PNG。结论与实测记录见 [`docs/spikes/shell-thumbnail.md`](../../docs/spikes/shell-thumbnail.md)。

本目录是独立的 Cargo workspace（`Cargo.toml` 自带空的 `[workspace]` 表），不加入根 workspace。
依赖版本固定：`windows = "=0.101.0"`、`png = "=0.18.1"`；edition 2024。

## 用法

```powershell
# 在 spikes/shell-thumbnail 下运行
cargo run -- <input> <output.png> [--size 480] [--timeout-ms 30000] [--allow-bigger]

# 对比「在主消息循环线程直接调用」与「在专用 STA 工作线程调用」时的 UI 阻塞
cargo run -- ui-check <input> [--size 480] [--iterations 20] [--timeout-ms 30000]

cargo run -- --help
```

- `<input>`：图片、视频或任意文件路径（也接受目录，Shell 会返回文件夹图标式缩略图）。
- `<output.png>`：输出为 8-bit RGBA PNG（直通 alpha；不做 JPEG 压缩，也不做旧版的 480px 二次缩放）。
- `--size`：向 Shell 请求的正方形包围盒边长（像素），默认 480（与旧 WPF 版一致）。
- `--timeout-ms`：等待 STA 工作线程的超时，默认 30000（与旧 WPF 版一致）。
- `--allow-bigger`：额外或上 `SIIGBF_BIGGERSIZEOK (0x1)`（旧版第二遍调用使用的标志）。

退出码：

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功写出缩略图 |
| 1 | 失败（路径被 Shell 拒绝、COM/GDI/PNG 错误、未归类的 HRESULT） |
| 2 | Shell 接受了该 item，但没有缩略图（`status: no-thumbnail`，如 `0x8004B200 WTS_E_FAILEDEXTRACTION`） |
| 3 | 等待 STA 工作线程超时 |
| 4 | 用法错误 |

## 实现要点

- 每次提取都新建一个名为 `FrameShelf.ShellThumbnails.STA` 的线程：`CoInitializeEx(None, COINIT_APARTMENTTHREADED)`
  → `SHCreateItemFromParsingName::<IShellItemImageFactory>` → `GetImage(SIZE{cx,cy}, SIIGBF_THUMBNAILONLY)`
  → `CoUninitialize`。调用线程用 `mpsc::recv_timeout` 等待结果，超时返回退出码 3。
- 像素读取：`GetObjectW` 取实际宽高，`GetDC(None)` + `GetDIBits`（`biHeight = -height` 自上而下、32bpp、`BI_RGB`）
  读成 BGRA，再换成 RGBA。`HBITMAP` 用 `DeleteObject` 释放。
- Alpha：全部为 0 时强制视为不透明（防御性处理）；否则原样保留通道（本机实测 Shell 返回直通 alpha，
  **不能**做反预乘）。详见结论文档。

## 测试素材（放在临时目录，不进仓库）

```powershell
$m = "$env:LOCALAPPDATA\Temp\opencode\spikes-media"
New-Item -ItemType Directory -Force -Path $m | Out-Null
ffmpeg -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=1280x720:rate=30" -t 2 -pix_fmt yuv420p -c:v libx264 "$m\sample.mp4"
ffmpeg -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=1600x1200" -frames:v 1 -q:v 2 "$m\sample.jpg"
ffmpeg -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=640x360" -frames:v 1 "$m\sample.png"
ffmpeg -hide_banner -loglevel error -y -f lavfi -i "color=c=black:s=128x128,format=rgba,geq=r=100:g=150:b=200:a=128" -frames:v 1 "$m\semi2.png"
Set-Content "$m\plain.txt" "not a thumbnailable file"
Set-Content "$m\blob.unknownext" "unknown"
[IO.File]::WriteAllBytes("$m\empty.jpg", @())
```
