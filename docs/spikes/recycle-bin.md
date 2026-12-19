# 回收站 Spike 结论（recycle-bin）

## 结论摘要

- **可行**：Rust（`windows = "=0.101.0"`）可以用 `IFileOperation` 把普通文件和目录树移入回收站
  （`FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT`，值 `0x0454`），
  `SHFileOperationW` 兜底同样可用；原路径在成功后不存在，被占用/缺失时保持原样并失败。
- **失败码可以映射为可读错误，但 `IFileOperation` 必须接 `IFileOperationProgressSink`**：
  - 不存在的路径：`SHCreateItemFromParsingName` 返回 `0x80070002 ERROR_FILE_NOT_FOUND`；
    `SHFileOperationW` 返回 Win32 码 `2 ERROR_FILE_NOT_FOUND`。
  - 被独占打开的文件（`share_mode(0)`）：`IFileOperation::PerformOperations()` **返回 S_OK**，
    只有 `GetAnyOperationsAborted()` 为 true，**顶层 API 拿不到 HRESULT**；在
    `IFileOperationProgressSink::PostDeleteItem(hrStatus)` 里拿到
    `0x80270027 COPYENGINE_E_SHARING_VIOLATION_SRC`（Windows SDK `sherrors.h`），可映射为"文件正被其他进程使用"。
    `SHFileOperationW` 直接返回 Win32 码 `32 ERROR_SHARING_VIOLATION`。
  - 被占用文件的耗时差异明显：`IFileOperation` ≈ 46 ms，`SHFileOperationW` ≈ 1.0 s。
- **线程模型**：每个操作在新建的工作线程上 `CoInitializeEx(None, COINIT_APARTMENTTHREADED)` →
  执行 → `CoUninitialize`，调用方 `recv_timeout(30 s)`。微软文档要求 `IFileOperation` 在 STA 线程创建；
  本机实测 MTA 对普通文件也能成功，甚至跳过 `CoInitializeEx` 在特定进程状态下也能成功，但新进程里
  直接 `CoCreateInstance(CLSID_FileOperation)` 会返回 `0x800401F0 CO_E_NOTINITIALIZED`。
  **结论：始终显式在专用 STA 线程上初始化 COM，不要依赖隐式初始化或 MTA 的偶然成功。**
- **`PerformOperations` 是同步阻塞调用**（实测普通文件 27–340 ms，占用文件约 1 s），
  Phase 1 应放到后台线程，不要放在 UI 线程上（与 shell-thumbnail 的结论一致；本 spike 未单独做 UI 探测）。

## 环境

- Windows 11 25H2（注册表 ProductName 显示 Windows 10 Home China），OS Build 26200.9711，x64
- `rustc 1.100.1 (20ddd0173 2026-11-25)` / `cargo 1.100.1`，host `x86_64-pc-windows-msvc`
- `windows = 0.101.0`、`windows-core = 0.101.0`（`#[windows::core::implement]` 宏展开需要直接依赖 `windows_core`）
- 所有测试只在 `C:\Users\chenf\AppData\Local\Temp\opencode\recycle-test*\` 下的临时目录进行，未触碰仓库或用户数据。
  多次自测把约几十个小测试文件移入了本机回收站（都是 `%TEMP%` 下的临时文件），没有清空回收站。

## Demo 与用法

- 路径：`spikes/recycle-bin/`（独立 Cargo workspace，`[workspace]` 为空表，edition 2024，依赖版本写死）
- 文件：`Cargo.toml`、`src/main.rs`、`README.md`

```powershell
cd spikes\recycle-bin
cargo run -- <path> [--method ifileoperation|shfileoperation] [--apartment sta|mta|none] [--timeout-ms 30000]
cargo run -- self-test C:\Users\chenf\AppData\Local\Temp\opencode\recycle-test7
cargo run -- --help
```

退出码：`0` 成功 / 自测通过；`1` 失败 / 自测不符；`3` 超时；`4` 用法错误。

`self-test <dir>` 有安全限制：`<dir>` 规范化后必须位于 `%TEMP%` 之下，否则拒绝运行；它只创建并回收
`recycle-bin-selftest-<pid>\` 下的一次性文件/目录。

## 使用的 API 与线程模型

| 步骤 | `IFileOperation`（主路径） | `SHFileOperationW`（兜底） |
| --- | --- | --- |
| COM | `CoInitializeEx(None, COINIT_APARTMENTTHREADED)` / `CoUninitialize` | 同样显式 STA 初始化（实测不初始化也能工作，但保持统一） |
| 创建 | `CoCreateInstance(&FileOperation, None, CLSCTX_ALL)` | `SHFILEOPSTRUCTW` |
| 参数 | `SetOperationFlags(FOF_ALLOWUNDO \| FOF_NOCONFIRMATION \| FOF_NOERRORUI \| FOF_SILENT)`（`0x0454`） | `wFunc = FO_DELETE`，`fFlags = 0x0454`（`u16`） |
| item / 路径 | `SHCreateItemFromParsingName::<IShellItem>(NUL 结尾 UTF-16 路径, None)` | `pFrom` = 路径 + **双 NUL** 结尾 |
| 删除 | `DeleteItem(&item, &sink)` → `PerformOperations()` → `GetAnyOperationsAborted()` | `SHFileOperationW(&mut info)`，检查返回值（Win32 码）与 `fAnyOperationsAborted` |
| 精确错误 | 自定义 `IFileOperationProgressSink`，在 `PostDeleteItem(hrStatus)` 记录逐项 HRESULT | 返回码本身就是 Win32 错误码 |

线程模型：`recycle_on_worker` 每次 `thread::Builder::spawn` 一个 `FrameShelf.RecycleBin.Worker` 线程，
在其中显式选择 `COINIT_APARTMENTTHREADED` / `COINIT_MULTITHREADED` / 不初始化（仅实验），成功则结束时
`CoUninitialize`；调用方 `recv_timeout(timeout)`（默认 30 s）。超时返回退出码 3；工作线程无法被取消，
CLI 退出时由进程终止（实测 `--timeout-ms 1` 超时后文件仍存在）。

## 关键坑与实测证据

### 1. NUL 结尾的宽字符串（踩过的真实 bug）

`SHCreateItemFromParsingName` 的 `PCWSTR` 需要 NUL 结尾。最初 `wide_os` 只做了 `encode_wide().collect()`，
没补 0：对着**确实存在**的文件，`SHCreateItemFromParsingName` 会随堆内存内容偶发返回
`0x80070002 ERROR_FILE_NOT_FOUND`，对目录还出现过 `0x80070057 E_INVALIDARG`；连续运行时一度
"前 9 次成功、之后全部失败"，看起来像 STA/系统状态问题，实际是越界读取。补上结尾 NUL 后，
同一批 STA 测试 8/8、以及多轮自测全部稳定通过。
**教训：`SHCreateItemFromParsingName` 返回 `ERROR_FILE_NOT_FOUND` 不一定代表文件不存在，先检查路径缓冲区。**

### 2. `IFileOperation` 的错误要分三层看

对 `share_mode(0)` 独占打开的文件：

- `CoCreateInstance` / `SetOperationFlags` / `SHCreateItemFromParsingName` / `DeleteItem` 全部成功；
- `PerformOperations()` **返回 `S_OK`**；
- `GetAnyOperationsAborted()` 返回 `TRUE`；
- 不带 progress sink 时只能得到"aborted"，没有 HRESULT（实测输出 stage `IFileOperation::GetAnyOperationsAborted`，
  文件仍在原路径）；
- 传入自定义 sink 后，`PostDeleteItem` 收到 `hrdelete = 0x80270027`，即
  `COPYENGINE_E_SHARING_VIOLATION_SRC`（`sherrors.h`：Sharing Violation on source），CLI 映射为
  "the file is in use by another process (sharing violation)"。

`sherrors.h` 里同族错误可在 Phase 1 一并映射：`0x80270021/22`（源/目标拒绝访问）、
`0x80270023/24`（源/目标路径不存在）、`0x80270027/28`（源/目标共享冲突）、`0x80270020`（目标是根目录）。

### 3. 两套错误码体系

- `IFileOperation` 返回 **HRESULT**：Win32 派生 `0x8007xxxx`（如 `0x80070002`、`0x80070020`）或 Shell copy-engine
  的 `0x8027xxxx`（如 `0x80270027`）；`CO_E_NOTINITIALIZED = 0x800401F0` 来自 COM。
- `SHFileOperationW` 返回 **Win32 错误码**（`2`、`32`…），不是 HRESULT；还附带 `fAnyOperationsAborted`。
- 可读错误来源：`windows_core::Error::from_hresult(hr).message()` 内部调用 `FormatMessageW`
  （本机中文系统返回中文消息）；Win32 码用 `HRESULT_FROM_WIN32(code)`（`0x80070000 | code`）复用同一路径。
  `0x80270027` 没有系统消息文本（输出只有十六进制），名称取自 SDK 头 `sherrors.h`；CLI 内置了少量
  常见 HRESULT/Win32 名称表并给出 reason 分类。
- 要用 Unicode 名称：使用 `*W` API 与 UTF-16 路径；实测 `回收站 测试.txt` 通过 `IFileOperation` 正常回收（`exists_after: false`）。

### 4. 是否需要 STA / 能否跳过 COM 初始化（实测）

- 文档要求 `IFileOperation` 在 STA 线程创建；spike 默认 STA，全部成功。
- 观察项 `observe_mta_ifileoperation`（`COINIT_MULTITHREADED`）在自测中成功（普通文件，`exists_after: false`）。
  这说明在本机对普通文件系统项 MTA 也能跑，但不代表对接 Shell 扩展、云占位文件等场景安全；**不要把 MTA 当作可用方案**。
- 观察项 `observe_none_ifileoperation`（不调用 `CoInitializeEx`）：
  - 全新进程、`--apartment none` 单独执行：`CoCreateInstance(CLSID_FileOperation)` 失败，
    `0x800401F0 CO_E_NOTINITIALIZED: 尚未调用 CoInitialize。`，文件保持原样。
  - 但在 `self-test` 进程里（之前已有多轮 STA/MTA 工作线程使用过 Shell/COM），同一路径却成功了；
    另外做过一次顺序实验：把 `SHCreateItemFromParsingName` 放在 `CoCreateInstance` 之前且不初始化 COM，
    也能成功回收（推测 Shell 的 item 创建过程在未初始化线程上做了隐式 COM 初始化；随后在同一进程中
    新建的线程也受影响）。机制未深究，结论是**不可依赖隐式初始化，必须自己 `CoInitializeEx`**。
- `SHFileOperationW` 在 `--apartment none` 下也成功（该 API 不强制调用方初始化 COM）。
- 这些结果都只针对普通临时目录文件；**生产代码按文档使用专用 STA 线程**。

### 5. 标志与 UI

`FOF_ALLOWUNDO` 让删除进入回收站；`FOF_NOCONFIRMATION` 不弹确认框；`FOF_NOERRORUI` 不弹错误框；
`FOF_SILENT` 不显示进度对话框（值合计 `0x0454`）。没有 `FOF_NOERRORUI | FOF_SILENT` 时，被占用文件
在 GUI 进程里可能弹 UI，这就是 IFileOperation 需要 progress sink 才能静默拿到错误码的原因。
自测中被占用文件没有弹任何 UI。

### 6. 自测覆盖的用例（`--timeout-ms 1` 超时另测）

- 普通文件 → `IFileOperation` 成功；`SHFileOperationW` 成功
- 目录树（含 `nested\payload.txt`）→ 两者都成功
- 不存在路径 → 两者都失败并给出明确错误码
- 被本进程 `OpenOptions::share_mode(0)` 独占打开的文件 → 两者都失败、文件保留、错误码可读
- 观察项：MTA 普通文件、不初始化 COM 的 `IFileOperation` / `SHFileOperationW`
- 非 ASCII 路径（`回收站 测试.txt`）→ 成功

## 实测结果（命令 + 输出）

### 自测（最终代码，`recycle-test7`）

```powershell
spikes\recycle-bin\target\debug\spike-recycle-bin.exe self-test C:\Users\chenf\AppData\Local\Temp\opencode\recycle-test7
```

关键输出（完整输出的 11 个 case 摘要）：

| case | apartment | 结果 | 耗时（com_init / worker / op） | exists_after | verdict |
| --- | --- | --- | --- | --- | --- |
| `file_ifileoperation` | sta | ok | 2.031 / 74.404 / 71.177 ms | false | PASS |
| `dir_ifileoperation` | sta | ok | 1.539 / 49.180 / 46.615 ms | false | PASS |
| `file_shfileoperation` | sta | ok | 0.939 / 29.493 / 27.736 ms | false | PASS |
| `dir_shfileoperation` | sta | ok | 0.760 / 47.679 / 46.130 ms | false | PASS |
| `missing_ifileoperation` | sta | failed：`SHCreateItemFromParsingName(IShellItem)` `0x80070002 ERROR_FILE_NOT_FOUND (HRESULT_FROM_WIN32(2)): 系统找不到指定的文件。` | 0.376 / 2.038 / — | false | PASS |
| `missing_shfileoperation` | sta | failed：`SHFileOperationW(FO_DELETE)` `2 (ERROR_FILE_NOT_FOUND): 系统找不到指定的文件。`，`fAnyOperationsAborted: false` | 0.404 / 6.516 / — | false | PASS |
| `locked_ifileoperation` | sta | failed：`IFileOperation::PostDeleteItem(hrStatus)` `0x80270027 COPYENGINE_E_SHARING_VIOLATION_SRC`，reason: file is in use | 0.749 / 45.603 / — | true | PASS |
| `locked_shfileoperation` | sta | failed：`SHFileOperationW(FO_DELETE)` `32 (ERROR_SHARING_VIOLATION): 另一个程序正在使用此文件，进程无法访问。`，`fAnyOperationsAborted: false` | 1.825 / 1036.390 / — | true | PASS |
| `observe_mta_ifileoperation` | mta | ok | 0.004 / 29.127 / 28.960 ms | false | OBSERVE |
| `observe_none_ifileoperation` | none | ok（注意：受同进程先前 COM 初始化影响，新进程会 `CO_E_NOTINITIALIZED`） | 0.000 / 26.119 / 25.980 ms | false | OBSERVE |
| `observe_none_shfileoperation` | none | ok | 0.000 / 32.146 / 32.007 ms | false | OBSERVE |

```text
summary: passed=8 failed=0 observed=3
[self-test exit=0]
```

被占用文件的 `IFileOperation` 用例完整片段：

```text
case: locked_ifileoperation
  method: ifileoperation apartment: sta flags: 0x0454
  exists_before: true
  result: failed com_init_ms=0.749 worker_ms=45.603
  error: stage: IFileOperation::PostDeleteItem(hrStatus)
  error: code: 0x80270027 COPYENGINE_E_SHARING_VIOLATION_SRC
  error: reason: the file is in use by another process (sharing violation)
  exists_after: true
  verdict: PASS
```

### 单文件 CLI（最终代码，`recycle-test7`）

```text
> spike-recycle-bin.exe C:\...\recycle-test7\回收站 测试.txt --method ifileoperation
path: C:\Users\chenf\AppData\Local\Temp\opencode\recycle-test7\回收站 测试.txt
method: ifileoperation
apartment: sta
flags: FOF_ALLOWUNDO|FOF_NOCONFIRMATION|FOF_NOERRORUI|FOF_SILENT (0x0454)
exists_before: true
timings_ms: com_init=2.722 op=74.545 worker_total=79.137 (init_hr=none)
status: ok
exists_after: false
[exit=0]
```

```text
> spike-recycle-bin.exe C:\...\recycle-test7\missing.txt --method ifileoperation
exists_before: false
timings_ms: com_init=3.516 op=-1.000 worker_total=17.956 (init_hr=none)
status: failure
error: stage: SHCreateItemFromParsingName(IShellItem)
error: code: 0x80070002 ERROR_FILE_NOT_FOUND (HRESULT_FROM_WIN32(2)): 系统找不到指定的文件。
error: reason: the path does not exist or is not reachable (missing file/directory)
exists_after: false
[exit=1]
```

```text
> spike-recycle-bin.exe C:\...\recycle-test7\none-fresh.txt --apartment none
timings_ms: com_init=0.000 op=-1.000 worker_total=0.436 (init_hr=none)
status: failure
error: stage: CoCreateInstance(CLSID_FileOperation)
error: code: 0x800401F0 CO_E_NOTINITIALIZED: 尚未调用 CoInitialize。
error: reason: COM is not initialized on this thread (CO_E_NOTINITIALIZED)
exists_after: true
[exit=1]
```

### 超时路径

`--timeout-ms 1` 连续 3 次：均打印 `status: timeout` / `no result within 1 ms (waited 14.8 / 5.7 / 6.2 ms)`、
退出码 3；300 ms 后检查文件仍然存在（CLI 退出时工作线程被终止，没有发生"报告超时但后台已删掉"的情况）。
没有构造真实挂死的 Shell 操作来验证超时后的长期行为。

## 与旧 C# 实现的差异

旧实现：`legacy/wpf/src/FrameShelf.App/Services/LibraryOrganizer.cs` 的 `RecycleFile` / `RecycleDirectory`
（`FileSystem.DeleteFile/DeleteDirectory(path, UIOption.OnlyErrorDialogs, RecycleOption.SendToRecycleBin)`），
在 `DeleteMediaFilesAsync` / `DeleteFolderAsync` 里经 `Task.Run` 调用。

| 方面 | 旧 C#（WPF） | 本 spike |
| --- | --- | --- |
| API | `Microsoft.VisualBasic.FileIO.FileSystem.DeleteFile/DeleteDirectory`（内部走 `SHFileOperation` 系） | 主路径 `IFileOperation` + progress sink；兜底 `SHFileOperationW` |
| 线程/COM | `LibraryOrganizer` 自己不调用 `CoInitializeEx`，由 `Task.Run` 在线程池（MTA）上执行，依赖 VB 实现的内部处理 | 每次新建工作线程并显式 `CoInitializeEx(COINIT_APARTMENTTHREADED)`，调用方 30 s 超时 |
| UI 选项 | `UIOption.OnlyErrorDialogs`（由 VB 实现拼装 flags，可能弹出错误 UI） | 显式 `FOF_NOERRORUI \| FOF_SILENT`，完全无 UI；错误通过 HRESULT/Win32 码返回 |
| 错误信息 | 文件删除把 `FileNotFoundException` / `DirectoryNotFoundException`（存在性检查后消失）当成功；其他 `IOException`/`UnauthorizedAccessException` 变成 `"{name}：{exception.Message}"`；文件夹删除失败包装成 `InvalidOperationException("无法删除文件夹…请确认其中的文件没有被其他程序占用")` | 缺失路径返回明确错误（不按成功处理）；被占用文件返回 `0x80270027` 或 Win32 `32` 及 reason；Phase 1 需要按旧行为把"存在性检查后消失"当成功，并把共享冲突映射成旧的中文提示 |
| 缺失路径 | 文件：调用前 `File.Exists` 为 false 时跳过删除；文件夹：`Directory.Exists` 为 false 时跳过删除 | CLI 不做跳过，交给 Shell 报错（`0x80070002` / `2`）；`exists_before` 仅用于报告与自测判定 |
| 错误码精度 | VB 异常只给 .NET 异常类型/消息；`IOException` 文本可能不区分共享冲突 | `IFileOperation` 顶层只有 aborted 布尔；progress sink 的 `PostDeleteItem` 给出 `0x80270027`，`SHFileOperationW` 给出 `32`，可精确映射 |
| 大目录/进度/取消 | 无进度回调、不可取消；`DeleteFolderAsync` 在删除前不检查内部文件占用 | 同样无进度/取消；`PerformOperations` 同步执行，建议后台线程调用 |

## 未验证项

- **从回收站还原**：只验证了原路径消失与 Shell 报告成功，没有验证 `$Recycle.Bin` 中的 `$I/$R` 文件、也没有实际还原
  来确认"可撤销"。目录树回收同理。
- **跨进程独占锁**：用同一进程内的 `share_mode(0)` 文件句柄模拟占用；没有用另一个进程或 Office/Explorer
  的真实锁场景测试。也没有测试只读文件、只读目录、隐藏/系统属性文件、权限拒绝（`ERROR_ACCESS_DENIED`）。
- **网络路径 / 可移动磁盘 / 云占位文件**：没有回收站或 `FOF_ALLOWUNDO` 会退化为永久删除/失败的位置未测试。
- **长路径 / UNC / 符号链接 / 目录联接**：未测试（`SHFileOperationW` 传统上有 `MAX_PATH` 限制，长路径应走 `IFileOperation`，但本 spike 未验证）。
- **空目录、嵌套只读文件、回收站已满/被禁用/配额不足**：未测试。
- **多文件/批量（`DeleteItems`）、取消、进度回调**：`IFileOperation` 一次只删一个 item；没有验证批量队列、
  `IFileOperationProgressSink` 的取消/进度回调，也没有测试自测里的"目录不存在时 `SHFileOperationW` 是否真的删除"以外的怪路径（如通配符）。
- **超时后的长期行为**：只验证了 1 ms 超时 + CLI 进程退出；常驻进程里超时工作线程继续运行/最终在后台完成删除的
  竞争没有设计处理与测试；真实挂死的 Shell 操作未构造。
- **MTA / 不初始化 COM**：只在普通临时文件上观察过成功；Shell 扩展、虚拟文件夹、云盘占位符、`IFileOperation`
  在 MTA 下可能出现的问题未验证；生产代码按文档坚持 STA。
- **`UIOption.OnlyErrorDialogs` 与 `FOF_NOERRORUI` 的用户可见差异**：本 spike 全部无 UI，未对比旧版在错误时是否弹窗。
