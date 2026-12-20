# 更新路径验证记录（P5-15）

> 验证日期：2026-12-20  
> 环境：Windows 开发机 x64，真实窗口运行 `dist/FrameShelf/frameshelf.exe`  
> 验证脚本：`scripts/verify-update-path.ps1 -Phase Prepare` → 重新构建 → `-Phase Verify`  
> 结论：**通过**。重新执行 `scripts/build.ps1` 得到的新可执行文件可以继续打开旧构建创建/迁移的用户资源库与 `settings.json`，用户数据未被丢弃或改写。

## 1. 验证步骤

1. **Prepare（旧构建）**：在隔离目录 `target/update-path-verification/` 下复制 `tests/fixtures/legacy-library` 作为用户资源库，并写入自定义 `settings.json`（`%LOCALAPPDATA%` 通过环境变量重定向到隔离目录，不触碰真实用户配置）：
   - 定义 `itemsPerRow=6`、`playbackRate=1.5`、`duplicateToleranceMs=500`、`ratingNote="P5-15 update path check"`、`dialogSizes` 四个键、`recentLibraries` 指向该副本；
   - 用旧构建 `dist/FrameShelf/frameshelf.exe` 以 `--library` 打开，等待主窗口出现（`FrameShelf — 夹具资源库`），发送 `WM_CLOSE` 正常退出（exit code 0）；
   - 记录旧 exe SHA-256、资源库/媒体/缩略图文件哈希和 `settings.json` 稳定字段。
2. **模拟更新**：执行 `scripts/build.ps1`，重新编译并组装 `dist/FrameShelf/`（含更新后的许可证目录）。
3. **Verify（新构建）**：再次以相同隔离 `LOCALAPPDATA` 和 `--library` 打开同一资源库，等待主窗口、正常关闭，比较数据与设置。

## 2. 实测结果

| 项目 | 结果 |
| --- | --- |
| 旧构建 exe SHA-256 | `592dbb8c56c142a8f29c2d92fbe5383adb5f53399fe4091f6661ce4c604ccf31` |
| 重新构建后 exe SHA-256 | `02f8df94176e4a97c322de65ad6cc33361edad317eb6b67bb84a82852de86a23`（已变化，确认运行的是新构建） |
| 新构建版本信息 | `FrameShelf 0.1.0` |
| 启动结果 | 主窗口标题 `FrameShelf — 夹具资源库`，正常关闭，exit code 0 |
| 资源库数据对比 | 17 个非 `.frameshelf` 文件哈希全部一致；`.frameshelf` 中 8 个持久数据文件哈希全部一致（`library.db`、`library.json`、6 个缩略图） |
| 关键哈希 | `library.db = 18b4aed44d944757b1caa1dcd1ed4ca8ce0b3394a205dde2ac8cb29b152c0a96`；`library.json = 9004fd47df1732c94f7497f65f688bf651efa66b7a07a89967654fad3c4dedad`（前后一致） |
| 旧库内容保留 | `media=8`、`tags=5`、`tag_groups=3`、`media_tags=10`、`media_markers=3`、`media_metadata=8` |
| 未触发丢弃/损坏回退 | 未生成 `.frameshelf.discarded` 或 `settings.json.bad` |
| `settings.json` 稳定字段 | 窗口初始尺寸、分栏比例、`duplicateToleranceMs=500`、`itemsPerRow=6`、`playbackRate=1.5`、`ratingNote="P5-15 update path check"`、缓存上限、`recentLibraries` 路径/名称、四个 `dialogSizes` 全部保留（仅 `recentLibraries[].lastOpened` 按正常最近打开逻辑更新） |
| 额外运行时依赖 | `dist/FrameShelf/` 中无 `WebView2*.dll` / `WebView2Loader*.dll`；检测计数 0 |

> 说明：SQLite 的 `library.db-shm` / `library.db-wal` 是每连接临时文件，不视为用户数据，脚本比较时排除；`library.db` 本体哈希保持一致。  
> 验证结束后隔离目录保留在 `target/update-path-verification/`（已被 `.gitignore` 忽略），不进入发布物。
