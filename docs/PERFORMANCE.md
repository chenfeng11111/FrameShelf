# 性能基准记录（Phase 5 / P5-12）

> 状态：Rust 核心层 10k 媒体库基准已建立并记录；WPF 版本对照数据与界面层实机滚动/筛选帧率测试待补充。

## 1. 复现方式

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\benchmark-10k.ps1 `
  -Count 10000 -Runs 3 -OutputJson docs\PERFORMANCE_BASELINE_RUST.json
```

- 脚本先构建 `frameshelf-core` 的 release 示例 `benchmark_10k`，再直接运行 exe；
- 数据规模：10,000 条媒体（其中 2,000 个视频带时长/分辨率元数据，其余为图片），分布在 50 个二级文件夹；
- 每项指标取 3 次运行的中位数；峰值内存通过轮询进程 WorkingSet64 采样；
- 基准临时资源库创建在系统临时目录，运行结束后自动删除。

## 2. Rust 核心层基准（2026-12-20）

机器：当前 Windows 开发机（x64，release 构建）。

| 指标 | 中位数 |
| --- | ---: |
| 媒体总数 | 10000 |
| 视频数 | 2000 |
| 新建资源库 | 31.25 ms |
| 写入 10000 媒体 + 2000 条元数据 | 2032 ms |
| 重新打开资源库（open + store 初始化） | 1.61 ms |
| 默认查询全部媒体 | 11.80 ms |
| 文件夹筛选查询 | 0.52 ms |
| 文件名搜索 | 0.81 ms |
| 按「时长」降序排序 | 12.18 ms |
| 文件夹聚合计统计（get_folders） | 0.87 ms |
| 查询全部视频时长（查重输入） | 3.82 ms |
| 查重时长分组（regroup，200 组） | 1.14 ms |
| 进程峰值工作集内存 | 19.19 MB |

JSON 原始结果见 `docs/PERFORMANCE_BASELINE_RUST.json`。

## 3. 待补充

- 与 WPF 版本同一台机器、同一 10k 数据集的开库/筛选/滚动/查重耗时与内存对照（门禁 4：允许 ±20%，不应明显回退）。
- 界面层 10k 媒体下的实际虚拟滚动、筛选切换、查重扫描流畅度与 `CpuFirst::Maybe` / WARP 软件渲染环境验证。
- 机械硬盘上缩略图生成/时长索引的 IO 串行化与播放占用延后实测。
