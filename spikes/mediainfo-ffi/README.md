# mediainfo-ffi spike

Phase 0 技术验证：通过 `libloading` 动态加载 MediaInfo 原生库（`libmediainfo.dll`），调用 MediaInfo C API 读取视频的分辨率、时长、编码、码率、帧率。

独立 Cargo workspace（不加入根 workspace），edition 2024，唯一依赖 `libloading = "=0.9.1"`。

## 用法

```powershell
# 从归档 WPF 输出或 NuGet 缓存指定 DLL（不要把 DLL 复制进仓库）
cargo run --release -- --dll <path\to\libmediainfo.dll> <video.mp4> [more files...]

# 或通过环境变量
$env:MEDIAINFO_DLL = '<path\to\libmediainfo.dll>'
cargo run --release -- <video.mp4>

# 其他选项
cargo run --release -- --dll <dll> --json <video.mp4>
cargo run --release -- --dll <dll> --raw <video.mp4>
cargo run --release -- --dll <dll> --inform <video.mp4>
cargo run --release -- --dll <dll> --bench 50 <video.mp4>
cargo run --release -- --dll <dll> --version
cargo run --release -- --help
```

DLL 参考位置（本机）：

- `legacy/wpf/src/FrameShelf.App/bin/Debug/net10.0-windows10.0.19041.0/runtimes/win-x64/native/libmediainfo.dll`
- `%USERPROFILE%\.nuget\packages\mediainfo.core.native\26.10.0\runtimes\win-x64\native\libmediainfo.dll`

## 源码

- `src/mediainfo.rs`：C API 动态绑定（`MediaInfo_New/Delete/Open/Close/Get/Option/Inform/State_Get/Count_Get`）与 RAII 句柄。
- `src/main.rs`：CLI，按旧版 `MediaInfoMetadataService` 的字段语义（包括码率 = 文件大小 × 8 / 时长、帧率优先 `FrameRate_Num / FrameRate_Den`）输出结果。

结论与实测记录见 `docs/spikes/mediainfo-ffi.md`。
