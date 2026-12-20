# 性能基准记录（Phase 5 / P5-12）

> 状态：**完成**。Rust 核心层与 WPF 版本在同机、同一 10k 数据集上完成对照（全部指标满足 ±20% 门禁且 Rust 更快/更省内存）；补充 Rune 无头界面层滚动/筛选基准与无独显 CPU 渲染 / WARP 环境回归。

## 1. 环境与复现方式

测试机器：Windows 11 专业版（`10.0.26300`，x64），Intel Core i5-12400（6 核 12 线程），63.8 GB 内存。

```powershell
# Rust 核心层（10k 媒体库：开库/写库/查询/筛选/搜索/排序/查重）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\benchmark-10k.ps1 `
  -Count 10000 -Runs 3 -OutputJson docs\PERFORMANCE_BASELINE_RUST.json

# WPF 归档版本同数据集对照（引用 legacy/wpf 项目，直接测业务/存储层）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\benchmark-wpf-10k.ps1 `
  -Count 10000 -Runs 3

# ±20% 门禁对比（WPF 脚本结束时自动执行，也可单独运行）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\compare-performance.ps1 `
  -RustJson docs\PERFORMANCE_BASELINE_RUST.json `
  -WpfJson docs\PERFORMANCE_BASELINE_WPF.json `
  -OutputJson docs\PERFORMANCE_COMPARISON.json

# Rune 无头界面层（CPU 布局/绘制：加载、筛选重载、连续滚动）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\benchmark-ui-10k.ps1 `
  -Count 10000 -Runs 3
```

- 数据规模：10,000 条媒体（约 80% 图片、20% 视频带时长/分辨率元数据，200 组重复时长），分布在 50 个二级文件夹；
- 每项指标取 3 次运行的中位数；峰值内存通过轮询进程 `WorkingSet64` 采样；临时资源库运行后自动删除；
- WPF 对照脚本在 `target/wpf-bench/` 生成临时控制台工程引用归档的 `legacy/wpf/src/FrameShelf.App`，不修改归档源码；它测量业务/存储层耗时，不包含 WPF 渲染管线（界面层由 Rune 无头基准单独衡量）；
- 门禁口径：所有指标越低越好，要求 `Rust <= WPF * 1.20`（允许 Rust 比 WPF 慢 20% 以内），数据条数与查重组数必须完全一致。

## 2. Rust 核心层基准（2026-12-20，3 次中位数）

| 指标 | 中位数 | JSON 键 |
| --- | ---: | --- |
| 媒体总数 | 10000 | `media_count` |
| 视频数 | 2000 | `video_count` |
| 新建资源库 | 29.02 ms | `create_ms` |
| 写入 10000 媒体 + 2000 条元数据 | 2032.72 ms | `seed_ms` |
| 重新打开资源库（open + store 初始化） | 1.74 ms | `reopen_ms` |
| 默认查询全部媒体 | 13.43 ms | `query_all_ms` |
| 文件夹筛选查询 | 0.42 ms | `query_folder_ms` |
| 文件名搜索 | 0.79 ms | `search_ms` |
| 按「时长」降序排序 | 13.99 ms | `sort_duration_desc_ms` |
| 文件夹聚合计统计（get_folders） | 0.90 ms | `folders_ms` |
| 查询全部视频时长（查重输入） | 4.24 ms | `video_durations_ms` |
| 查重时长分组（regroup，200 组） | 0.95 ms | `duplicate_regroup_ms` |
| 进程峰值工作集内存 | 18.96 MB | `peak_working_set_mb` |

原始结果：`docs/PERFORMANCE_BASELINE_RUST.json`。

## 3. WPF 版本对照（2026-12-20，3 次中位数）

| 指标 | Rust | WPF | Rust 相对 WPF | 门禁 ±20% |
| --- | ---: | ---: | ---: | :---: |
| 新建资源库 | 29.02 ms | 125.12 ms | -76.8% | 通过 |
| 写入 10000 媒体 + 2000 条元数据 | 2032.72 ms | 14698.92 ms | -86.2% | 通过 |
| 重新打开资源库 | 1.74 ms | 12.30 ms | -85.9% | 通过 |
| 默认查询全部媒体 | 13.43 ms | 45.64 ms | -70.6% | 通过 |
| 文件夹筛选查询 | 0.42 ms | 3.34 ms | -87.4% | 通过 |
| 文件名搜索 | 0.79 ms | 4.38 ms | -82.0% | 通过 |
| 按「时长」降序排序 | 13.99 ms | 37.68 ms | -62.9% | 通过 |
| 文件夹聚合计统计 | 0.90 ms | 4.10 ms | -78.0% | 通过 |
| 查询全部视频时长 | 4.24 ms | 12.67 ms | -66.5% | 通过 |
| 查重时长分组（200 组） | 0.95 ms | 7.93 ms | -88.0% | 通过 |
| 进程峰值工作集内存 | 18.96 MB | 70.90 MB | -73.3% | 通过 |

结论：全部指标通过 ±20% 门禁，Rust 核心层各项耗时比 WPF 快约 63%–88%，峰值工作集内存约为 WPF 的 27%（注意 WPF 进程包含 .NET 运行时基础内存）。机器可读对照见 `docs/PERFORMANCE_COMPARISON.json`，WPF 原始结果见 `docs/PERFORMANCE_BASELINE_WPF.json`。

## 4. Rune 无头界面层基准（2026-12-20，3 次中位数）

使用 `crates/frameshelf-app/examples/benchmark_ui_10k.rs` 在 headless Runtime（CPU 布局与绘制，不启用 GPU）中加载同一 10k 数据集：

| 指标 | 中位数 |
| --- | ---: |
| 加载资源库快照（查询 + 文件夹树 + 标签/缺失检查 + 状态安装） | 139.79 ms |
| 首个界面帧（10k 虚拟化网格） | 26.60 ms |
| 评分筛选重载（AtLeast(4)，3332 条结果） | 52.22 ms |
| 连续滚动 60 帧（每滚轮刻度一行）平均帧耗时 | 1.50 ms |
| 连续滚动 60 帧最大帧耗时 | 3.00 ms |
| 连续滚动 60 帧总耗时 | 89.91 ms |
| 进程峰值工作集内存 | 42.16 MB |

60 帧连续滚动最大帧耗时 3.00 ms（远低于 16.7 ms/60fps 帧预算），说明 10k 媒体下虚拟化网格滚动不卡顿；原始结果见 `docs/PERFORMANCE_BASELINE_UI_RUST.json`。

### 无独显 / WARP 环境验证

当前固定 revision 的 Rune 使用 `CpuFirst::{Auto, Gpu, Only, Off}`（没有 `CpuFirst::Maybe` 枚举；默认 `Auto` 在仅有 WARP 等软件适配器或没有 GPU 时保持在 `CpuPainter`/CPU 路径）。通过便携 zip 解压后的隔离环境分别验证：

- `scripts\verify-clean-package.ps1 -RendererMode cpu-only`（`RUNE_CPU_FIRST=only`，强制 CPU 渲染）：窗口正常打开夹具资源库并退出 0；
- `scripts\verify-clean-package.ps1 -RendererMode warp`（`RUNE_CPU_FIRST=off` + `WGPU_ADAPTER_NAME="Microsoft Basic Render Driver"`，强制软件 WARP 适配器）：窗口正常打开夹具资源库并退出 0；
- 两种模式都同时验证 `msvcp140.dll` / `vcruntime140.dll` / `vcruntime140_1.dll` 从包目录加载、仅系统 `PATH` 与隔离 `LOCALAPPDATA` 下可运行。

## 5. 说明与后续人工项

- 性能对照与滚动/筛选基准已在同一机器完成并存档，满足门禁 4（Rust 不明显回退，实测全面优于 WPF）。
- 机械硬盘上的缩略图生成/时长索引 IO 串行化与播放占用延后属于真实磁盘硬件行为，需在真实机械盘环境执行，纳入 P4-18 与 P5-10 人工回归清单，不是本次脚本基准可伪造的指标。
