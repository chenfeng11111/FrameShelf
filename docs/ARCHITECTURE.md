# 架构说明

FrameShelf 是面向本地媒体收藏的 Windows 桌面应用，当前实现采用 **Rust + Rune + libmpv + SQLite**。原 C# / WPF 实现仅保存在 `archive/wpf` 存档分支，不再参与当前构建。

## 1. Workspace 结构

```text
crates/
├─ frameshelf-core/          领域模型、纯规则、SQLite 存储、业务服务（无 UI / 平台依赖）
├─ frameshelf-version/       三段式版本号（零依赖，`frameshelf-core` / `frameshelf-update` 共用）
├─ frameshelf-media/         libmpv 播放与截帧、MediaInfo FFI、Skia 图片/动图与画面指纹
├─ frameshelf-platform-win/  Windows Shell、回收站、自然排序、单实例与窗口辅助
├─ frameshelf-update/        应用内更新：清单签名校验、WinHTTP 下载、解压校验、更新助手
├─ frameshelf-release-signer/ 发布用 Ed25519 密钥与清单签名工具
├─ frameshelf-ui/            Rune 界面层：AppState、主题、组件、视图、弹窗、快捷键
├─ frameshelf-app/           可执行入口与组合根
└─ frameshelf-test-support/  测试支撑：统一解析 `tests/fixtures` 夹具路径（各 crate 的 dev 依赖）
```

依赖方向：

- `frameshelf-ui`、`frameshelf-media`、`frameshelf-platform-win` 依赖 `frameshelf-core` 的模型与 trait 抽象。
- `frameshelf-app` 组合所有 crate，并注入真实平台/媒体实现。
- `frameshelf-core` 不依赖 Rune、Windows API 或网络；平台能力通过 trait 隔离，便于后续扩展远程媒体源或非 Windows 平台。
- `frameshelf-update` 只依赖零依赖的 `frameshelf-version`（版本号），不依赖 `frameshelf-core`，避免更新链路拖入 SQLite 等领域层依赖；`frameshelf-core::version` 保留为转发模块。

## 2. 核心层（frameshelf-core）

### 2.1 模型与纯规则

- `models/`：媒体记录与位置类型、资源库与清单、清单/设置、标签与标签分组、元数据、进度标记、查询与查重结果等；核心模型均支持 `serde` 序列化。
- `rules/`：批量重命名、名称校验、文件夹树/自然排序、浏览筛选、评分备注、播放倍速、三栏比例、窗口尺寸、元数据索引范围、查重聚类与画面 dHash 相似度等纯逻辑。

### 2.2 存储（SQLite）

- 使用 `rusqlite`（bundled SQLite）。
- 所有数据库写操作经单一有界工作线程/通道串行执行；读查询走独立的只读连接（WAL），互不阻塞。SQL 与主要磁盘 IO 在后台任务中执行，UI 线程不做阻塞式数据库访问。
- `MediaQuery` 支持 `limit` / `offset` 分页（未设置时保持全量兼容行为）。
- 数据布局与旧版兼容契约见 `docs/DATA_COMPATIBILITY.md`：`.frameshelf/library.json`、`library.db`（WAL、外键开启）。
- 表包括 `library_info`、`media`、`media_metadata`、`tag_groups`、`tags`、`media_tags`、`media_markers`、`folder_order`；存储层使用版本化迁移（`store/schema.rs` 的 `MIGRATIONS`），旧版 `schema_version = 1` 数据库打开时自动升级到当前版本（版本 2 增加标签分组支持）。
- 旧版资源库/设置可尝试读取；只有**确认损坏**（清单/设置 JSON 无法解析、数据库不是 SQLite 或已损坏）才允许丢弃旧数据：提示用户并在其显式确认后把 `.frameshelf` 改名为 `.frameshelf.discarded-<时间戳>`（绝不覆盖或删除已有备份），损坏的设置改名为 `settings.json.bad-<唯一标识>`，然后按新版格式重建。IO 错误、数据库被占用、格式版本不受支持等一律原样报错，不丢弃数据。

### 2.3 业务服务

- `services::library`：创建、打开与校验资源库。
- `services::settings`：`%LOCALAPPDATA%\FrameShelf\settings.json` 读写、字段清洗、旧字段换算与原子保存。
- `services::scanner` / `services::import`：按受支持扩展名枚举媒体，支持复制、剪切、仅引用三种导入方式，处理重名冲突、取消与空目录清理；传输前写入并落盘导入恢复日志（`.frameshelf/import-*.jsonl`，含源文件大小与修改时间），异常退出后打开资源库时只回滚元数据吻合的未登记文件，绝不误删外部竞态创建的同名文件。
- `services::organizer`：文件夹新建/重命名/删除、单文件与批量重命名、移动、移出（经平台回收站 trait，返回 `DeleteOutcome` 区分回收与永久删除）；删除前写入恢复日志（`.frameshelf/pending-delete-*.jsonl`），回收站成功后记录删除失败或崩溃时在下次打开补齐；所有库内记录路径经 `path_guard` 校验真实路径包含性。
- `services::thumbnails`：缩略图生成、资源库内 `<id>.jpg` 缓存、单飞去重、LRU 容量清理与播放占用协调。
- `services::metadata` / `services::metadata_indexer`：视频时长/编码等元数据读取与后台补齐。
- `services::duplicate_scan`：按时长容差聚类、dHash 画面二级分组（画面内容相似度容差可选完全相同 / 95% / 90%）、建议保留与手动合并。
- `services::playback`：播放占用租约协调，避免预览播放与缩略图/元数据读取互相干扰。

## 3. 媒体与平台

### 3.1 frameshelf-media

- `mpv`：动态加载 `libmpv-2.dll`，事件线程与属性观察，支持播放/暂停/停止/精确 seek/倍速/音量/静音。
- `mpv_thumbnail`：视频缩略图兜底截帧，复用随包 libmpv，不依赖外部 ffmpeg。
- `mediainfo`：通过 `libloading` 调用 MediaInfo C API。
- `image`：基于 `skia-safe` 的静态图/动图解码与缩放，含 EXIF 方向校正与帧数/文件大小/源尺寸/合成工作缓冲内存上限。
- `fingerprint`：缩略图 9×8 灰度 dHash。

### 3.2 frameshelf-platform-win

- Windows Shell 缩略图（`IShellItemImageFactory`，每个请求独立 STA 线程并带超时，避免阻塞后续请求）。
- 回收站（`IFileOperation`，按 Shell 真实结果返回，取消时等待工作线程收尾；执行前强制检查卷支持回收站，返回回收/永久删除结果）。
- 自然排序、默认程序打开与资源管理器定位（由组合根作为平台 Shell 动作注入 UI）。
- 单实例互斥与已有窗口激活、窗口位置/尺寸辅助。

## 4. 界面层（frameshelf-ui）

- `AppState` 持有资源库会话、文件夹树、标签字典、浏览查询/选择/排序/筛选、详情/评分/备注、预览播放状态、弹窗与查重窗口状态。
- 视图基于 Rune：工具栏、状态栏、可拖拽三栏布局、文件夹树、标签管理与选择器、虚拟化缩略图网格、预览/播放区、详情面板、查重窗口及各类弹窗。
- 高频数据（播放进度、音量、滚动等）与后台任务回写通过 Rune 运行时机制节流处理，长任务与文件系统检查在后台执行并回报进度；仅保留少量交互触发的轻量同步判断。
- 会修改文件的操作通过进行中的文件操作计数门禁关闭窗口、安装更新以及切换/关闭资源库，忙碌状态同时禁用工具栏相关按钮；平台 Shell 打开/定位通过 `ShellActions` 在后台执行。
- 支持亮色/暗色主题切换并持久化；窗口与分栏比例、弹窗尺寸等保存在应用设置中。
- `crates/frameshelf-app/tests/` 包含 Rune headless 界面测试与真实平台流程测试。

## 5. 组合根（frameshelf-app）

- 解析 `--library <path>` / `--library=<path>`，否则按最近资源库列表恢复，无可用资源库时进入空状态。
- 注入真实 Shell、libmpv、MediaInfo、Skia、回收站与设置服务。
- 负责主窗口与查重第二窗口的播放器生命周期、窗口位置恢复、单实例激活、拖放导入与后台任务回写。

## 6. 构建与发布

- `scripts/build.ps1`：构建 release 版 `frameshelf`，汇总原生 DLL、许可证、第三方声明、对应源码归档与版本信息，原子输出到 `dist/FrameShelf/`；支持 `-Zip` 生成便携压缩包。
- `scripts/fetch-libmpv.ps1` / `scripts/fetch-mediainfo.ps1`：下载并校验预编译 `libmpv-2.dll` 与固定版本 MediaInfo x64 DLL 包。
- `scripts/package-sources.ps1`：归档对应版本的 mpv / FFmpeg 源码与构建说明。
- `scripts/package-release.ps1` / `scripts/installer.iss`：生成自动更新包、`latest.json`、Ed25519 签名（签署后用客户端内置公钥复核）、按用户安装包与源码归档，关键资产缺失即失败；配合 `.github/workflows/release.yml` 在 `main` 版本号提交时按 `v<version>` 发布 GitHub Release（仅 `main` 可手动触发，经过 `release` 环境审批门）。
- `.github/workflows/ci.yml`：在推送/PR 上运行 `scripts/verify-rune-pin.ps1`、`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace --locked` 与发布材料校验。
- `scripts/verify-rune-pin.ps1`：校验 `.rune-pin.json`、workspace `Cargo.toml` 与 `Cargo.lock` 中的 Rune revision（含锁定的 commit）完全一致，防止 pin 只改了一部分。
- `rust-toolchain.toml`：把本地工具链固定为与 CI 相同的版本，避免编译器版本静默漂移。
- `scripts/version.ps1`：从 `Cargo.toml` 读取唯一三段式版本号，供发布脚本与 workflow 共用。
- `scripts/verify-release.ps1` / `verify-clean-package.ps1` / `smoke-package.ps1`：校验发布物、许可证材料与干净环境启动。
- `scripts/benchmark-10k.ps1` 与 `scripts/benchmark-ui-10k.ps1`：10k 媒体库核心层与无头界面性能基准。

应用内更新系统见 `docs/UPDATES.md`：版本号采用三段式 `major.minor.patch`（如 `1.0.0`、`1.1.0`）；`frameshelf-update` 通过 WinHTTP 检查 GitHub Release 的 `latest.json`（Ed25519 签名）并在应用内下载、校验、退出后由更新助手替换安装目录并重启；助手会核对目标目录正是发起更新的 `frameshelf.exe` 所在目录并在握手成功后才允许主程序退出。`.github/workflows/release.yml` 在 `main` 版本号提交时按 Release 是否存在判断走发布或仅预热缓存。

## 7. 测试分层

- 核心纯规则与模型单元测试（`frameshelf-core`）。
- `tempfile` 集成测试覆盖 SQLite schema/迁移/查询、导入、整理、缩略图缓存、查重、旧版夹具兼容等。
- Windows 平台与媒体实现测试（`frameshelf-platform-win`、`frameshelf-media`）。
- Rune headless UI 流程测试与端到端真实流程测试（`frameshelf-app/tests/`）。
- 仓库根 `tests/fixtures/` 下的旧版资源库夹具随仓库入库；夹具路径统一由 `frameshelf-test-support` 解析（默认 `<仓库根>/tests/fixtures`，可用 `FRAMESHELF_FIXTURES_DIR` 覆盖），各 crate 不再自行拼 `CARGO_MANIFEST_DIR/../..`。
