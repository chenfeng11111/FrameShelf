# Spike 5: 拖放与置顶时序（Rune）

独立 Cargo workspace（不属于根 workspace），验证资源管理器拖放导入、Drop 后主窗口到前台并打开导入窗口、原生文件/文件夹对话框、默认程序打开与资源管理器定位。

结论与实测记录见 [`docs/spikes/drag-drop.md`](../../docs/spikes/drag-drop.md)。

## 快速命令

```powershell
# github.com 直连不可用时只在当前 shell 设置镜像
$env:GIT_CONFIG_COUNT="1"; $env:GIT_CONFIG_KEY_0="url.https://gh-proxy.com/https://github.com/.insteadOf"; $env:GIT_CONFIG_VALUE_0="https://github.com/"

cd spikes/drag-drop

# 单元测试 + headless 集成测试（Rune 合成拖放 drop_files / drag_files）
cargo test

# 生成临时测试素材（C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/make-fixtures.ps1

# 构建 demo 与 Win32 拖放来源辅助程序
cargo build --bins

# 运行桌面 demo（可手动从资源管理器拖放）
cargo run --bin frameshelf-drag-drop

# headless 脚本 + PNG 快照
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-headless.ps1

# 真实窗口 + Win32 OLE 拖放来源（DoDragDrop + CF_HDROP）+ 截图 + 前台校验
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-real-drop.ps1 -Mode auto

# 原生对话框 / 默认程序打开 / 资源管理器定位实机探针
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/run-real-integrations.ps1
```

源码结构：

- `src/drop_rules.rs`：旧版 `BrowseDropRules` / `MediaFormats` 过滤语义移植与单元测试。
- `src/import_tree.rs`：拖入文件作为单条、文件夹递归保留子目录结构；安全上限与单元测试。
- `src/activation.rs`：`WindowHandle` 窗口控制（优先）+ `windows` crate `SetWindowPos` / `SetForegroundWindow` 兜底。
- `src/lib.rs`：Rune `AppState`、视图、Drop 回调与延迟到 `AppSpec::poll` 的提窗/打开导入窗口逻辑。
- `src/main.rs`：桌面入口（`App::on_ready` 捕获窗口句柄；可选 `FS_SPIKE_PROBE` 实机探针）。
- `src/bin/drop_source.rs`：Win32 拖放**来源**辅助程序（`IDataObject` 提供 `CF_HDROP` + `IDropSource` + `DoDragDrop`）。
- `tests/headless.rs`：Rune `Runtime` 合成拖放、过滤、时序、导入窗口、对话框/打开/定位请求测试。
- `scripts/*.ps1`：临时素材生成、headless 快照、真实拖放与系统集成验证脚本。
