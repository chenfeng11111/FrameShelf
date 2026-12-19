# spike-recycle-bin

Phase 0 技术验证：用 Rust + `windows` crate 把文件/目录移入 Windows 回收站，主路径为
`IFileOperation`（`FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT`），
`SHFileOperationW` 作为兜底。结论与实测记录见 [`docs/spikes/recycle-bin.md`](../../docs/spikes/recycle-bin.md)。

本目录是独立的 Cargo workspace（`Cargo.toml` 自带空的 `[workspace]` 表），不加入根 workspace。
依赖版本固定：`windows = "=0.101.0"`、`windows-core = "=0.101.0"`（`#[windows::core::implement]`
宏展开需要直接依赖 `windows_core`）；edition 2024。

## 用法

```powershell
# 在 spikes/recycle-bin 下运行
cargo run -- <path> [--method ifileoperation|shfileoperation] [--apartment sta|mta|none] [--timeout-ms 30000]

# 在临时目录里跑完整自测：普通文件、目录树、缺失路径、被独占占用的文件、MTA / 不初始化 COM 的观察项
cargo run -- self-test C:\Users\chenf\AppData\Local\Temp\opencode\recycle-test7

cargo run -- --help
```

- `<path>`：要移入回收站的文件或目录。默认 `ifileoperation` + `sta` + 30000ms 超时。
- `--method`：`ifileoperation`（默认）或 `shfileoperation`。
- `--apartment`：`sta`（默认，文档要求）、`mta`、`none`（跳过 `CoInitializeEx`，仅用于实验）。
- `self-test <dir>`：**只允许 `%TEMP%` 之下的目录**；每次运行会在该目录下新建
  `recycle-bin-selftest-<pid>\` 并只操作其中的一次性测试文件。不要把参数指向真实数据。

退出码：

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功移入回收站 / 自测全部符合预期 |
| 1 | 失败（操作出错、意外 HRESULT/Win32 错误码、被中止、自测不符） |
| 3 | 等待工作线程超时 |
| 4 | 用法错误 |

## 实现要点

- 每次操作新建工作线程：`CoInitializeEx(None, COINIT_APARTMENTTHREADED)` → 执行 → `CoUninitialize`；
  调用线程用 `mpsc::recv_timeout` 等待，超时退出码 3（进程退出时线程被终止）。
- `IFileOperation`：`CoCreateInstance(CLSID_FileOperation, CLSCTX_ALL)` → `SetOperationFlags(0x0454)` →
  `SHCreateItemFromParsingName::<IShellItem>`（**路径必须是 NUL 结尾的 UTF-16**）→
  `DeleteItem(item, &sink)` → `PerformOperations()` → `GetAnyOperationsAborted()`。
  带一个最小 `IFileOperationProgressSink`，从 `PostDeleteItem(hrStatus)` 取逐项 HRESULT
  （被占用文件实测为 `0x80270027 COPYENGINE_E_SHARING_VIOLATION_SRC`）。
- `SHFileOperationW`：`SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: 双 NUL 结尾路径, fFlags: 0x0454 }`，
  返回码是 Win32 错误码（不是 HRESULT），另外检查 `fAnyOperationsAborted`。
- 错误映射：`HRESULT` 打印十六进制 + 已知名称 + `windows-core` 的 `FormatMessageW` 系统消息；
  `SHFileOperationW` 的 Win32 码映射为 `HRESULT_FROM_WIN32(code)` 取系统消息，并附常见名称表
  （2/3/5/32/33/123/161/1223）与可读原因（缺失路径 / 被占用 / 拒绝访问等）。
