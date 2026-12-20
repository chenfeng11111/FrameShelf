# FrameShelf Rust + Rune 重写计划

> 目标：用 Rust 重写业务与系统能力层，用 **Rune**（原生 GPU 渲染 Rust UI 框架）重写 Windows 界面，播放后端采用 **libmpv**，交付与当前 WPF 版本**功能等价、可读取旧版数据文件（单向兼容）**的桌面应用；后续（Windows 等价完成后）再基于同一核心开发 **Android 版本**，支持通过**局域网访问另一台设备上的资源**。
>
> 许可证：本项目已确认调整为 **GPLv2+（GPL-2.0-or-later）**，与 GPLv2+ 的 libmpv / FFmpeg 兼容；发布时仍需履行源码提供与第三方许可声明义务。改用第三方预编译 libmpv 后，其 FFmpeg 以 `--enable-gpl --enable-version3` 构建，组合作品实际按 **GPLv3** 条款分发（项目自身的 GPL-2.0-or-later 允许这一点），详见 2.4。
>
> 平台与发布方式（已确认）：**先 Windows**；Rune 接受预发布形态，**基于固定 revision 开发**（可直接访问 GitHub）；libmpv / FFmpeg 使用**第三方预编译版本**（按 SHA-256 固定，`scripts/fetch-libmpv.ps1` 下载并校验，不再自行编译）；发布采用「下载源码 → 一键构建 → 运行构建产物（便携输出目录）」方式，方便通过更新源码后重新构建来升级。
>
> 基线版本：当前 C# / WPF 实现（约 22,000 行源码、9,000 行测试、546 个测试、12 个视图）。功能清单与交互细节以 `README.md`、`docs/ARCHITECTURE.md`、`docs/ROADMAP.md` 为准。
>
> Rune 参考：`github.com/anomalyco/rune`（MIT，预发布，pin 固定 `dev` revision；下文 API 名称以调研时的 `dev` 为准，实施时以实际 pin 的 revision 文档为准）。

---

## 1. 范围与验收标准

### 1.1 必须保持等价的功能

- 资源库：创建、打开、最近打开、`.frameshelf`（`library.json` + `library.db` + `thumbnails/`）目录布局
- 导入：复制 / 剪切 / 仅引用、拖放导入、冲突与重复处理、进度与取消、空目录清理
- 整理：文件夹树（自然排序、手动排序、置顶）、新建 / 重命名 / 删除文件夹、移动、单个与批量重命名（Windows 资源管理器规则）、移出到回收站、丢失文件标记
- 浏览：三栏布局与比例记忆、缩略图虚拟化网格（每行 2–10 个、Ctrl+滚轮缩放）、搜索 / 排序（含随机）/ 评分 / 标签筛选、键盘导航、多选
- 缩略图：Windows Shell 优先 → libmpv 视频截帧兜底 / Skia 图片兜底、库内缓存、1 GB LRU 上限、播放期间延后同文件生成
- 元数据：MediaInfo 读取（分辨率、时长、编码、码率、帧率）、后台时长索引（仅「时长」排序时按当前文件夹触发）
- 预览：图片大图（缩放、平移、适应、EXIF 方向）、GIF/WebP/APNG/AVIF 动图逐帧播放（含暂停/继续、帧数与内存上限）、视频播放（倍速、音量、进度、停止恢复封面、进度标记）
- 评分与标签：星级、标签、标签分组、全局评分备注、添加标签选择框
- 查重：按时长锚点聚类（4 档容差并持久化）、包含子文件夹、dHash 画面比对与二级分组、手动合并 / 设为保留 / 取消合并、结果窗口内嵌预览、移出资源库
- 应用级配置：`%LOCALAPPDATA%\FrameShelf\settings.json` 字段兼容（窗口与分栏比例、弹窗尺寸、缩放、播放倍速、最近资源库、缓存上限、查重容差、评分备注；旧版 `ffmpegPath` 读取时忽略）
- 系统集成：默认程序打开、定位文件夹（左树展开并滚动到可见）、置顶激活窗口、自然排序、回收站

### 1.2 不在本次（Windows 等价）重写范围

当前路线图中尚未实现的功能：设置页、文件夹变化监视、分页加载、日志与崩溃报告、多帧抽帧哈希、界面自动化测试全覆盖。架构上留出扩展点，但不纳入验收。

**后续里程碑（本期只做架构预留，不实现）**：Android 版本、局域网访问另一设备资源（桌面端服务端 + 移动端客户端）。实现顺序为 Windows 功能等价并稳定后进入 Phase 6。

### 1.3 关键验收门禁

1. **数据兼容（单向、最简单兼容）**：尝试读取旧版本创建的资源库与配置；读取成功则直接使用，读取失败则提示用户并丢弃旧数据，按新版格式创建新数据（不要求旧版本能打开新版本的数据）。
2. **配置兼容**：直接读取旧版 `settings.json`，字段语义与默认值一致。
3. **功能对等**：`README.md` 功能清单逐项回归通过；原 546 个测试中可迁移部分全部迁移并通过；关键界面交互可用 Rune headless 测试 + 人工清单双重验证。
4. **性能不回退**：打开大资源库、滚动缩略图网格、切筛选/排序、查重扫描期间界面不卡顿；机械硬盘上 IO 调度串行化原则保持不变。
5. **许可证合规**：随发布物提供 GPLv2+ 许可证全文、第三方许可声明、对应版本 mpv/FFmpeg 的源码获取方式（源码包或有效书面 offer）与构建说明；关于页包含相应署名。
6. **可发布**：源码可一键构建出便携目录（`dist/FrameShelf/`，含主程序、所需原生 DLL、许可与声明文件）并在干净的 Windows 10 2004+ / Windows 11 x64 环境直接运行，无 WebView2 等额外运行时依赖；更新方式为拉取新源码/标签后重新构建即可保留用户数据。

---

## 2. 目标架构

### 2.1 技术选型

| 层次 | 选型 | 说明 |
| --- | --- | --- |
| UI 框架 | **Rune**（固定 pin 一个 `dev` revision，期间不随意升级） | 单进程原生 GPU 渲染；视图为 Rust 函数，状态为 Rust 结构体，无 WebView / 无 JS / 无 IPC 序列化；已确认接受预发布形态，固定版本开发 |
| UI 组件 | `rune` 自带元素 + `rune-kit` | `Tree`/`FileTree`、`Table`、`SplitView`、`Dialog`、`Select`/`Combobox`、`Menu`/`context_menu`、`Slider`、`TextInput`/`TextArea`、`Progress`、`Toast` 等 |
| 业务编排 | `frameshelf-ui` crate | 所有界面状态、视图函数、组件、弹窗、主题 token、快捷键路由；布局尽量自适应，为后续 Android/小屏复用预留 |
| 后端逻辑 | Rust（Cargo Workspace） | 与 UI 同进程，直接调用 core 函数，无接口序列化层；数据访问经 `LibraryRepository` 抽象，区分本地资源库与后续远端资源库 |
| 异步与后台任务 | `rune::task::spawn` / `task::serve`、`Latest<T>`、`AppHandle::update` / `update_if` | 文件 IO、缩略图、元数据、查重、导入在 UI 线程之外执行 |
| 高频更新 | `Live<T>` / `LiveText`、`Tracked` / `Selector` / `region` / `memo` | 播放进度、音量、滚动、缩放、进度条不重建整棵视图；大列表用 `El::virtual_rows` / `virtual_items` |
| 数据库 | `rusqlite`（bundled） | 单工作线程串行访问，schema 与旧版完全一致；模型与查询结果保持可序列化，供后续局域网协议复用 |
| 图片解码 | `skia-safe`（或 Rune `rune-image` 解码 + `Pixels` 上传） | 静态图缩放/EXIF/动图逐帧合成、dHash 计算；解码结果以 RGBA `Pixels` 交给 Rune 绘制；Rune/`skia-safe` 在 Windows 与 Android 均可用 |
| 视频播放 | **libmpv（第三方预编译 GPL 构建）+ `El::native_view` 嵌入 HWND**（Windows，已定） | FFmpeg 覆盖全部现有容器/编码；`speed` + `audio-pitch-correction`（scaletempo2）实现 0.5×–2× 保音调变速；精确 seek、属性观察与事件模型清晰；项目已调整为 GPLv2+，可直接使用第三方 GPL 构建的 libmpv（预编译包内的 FFmpeg 以 `--enable-version3` 构建，组合作品按 GPLv3 分发）；Android 阶段采用对应 libmpv Android 构建与平台播放视图封装 |
| 元数据 | MediaInfo C API（`mediainfo` 动态库） | 或 CLI 兜底，接口保持原有语义；Android 阶段改用可移植方案或服务端返回的元数据 |
| 缩略图兜底 | libmpv 截帧（`vo=image`） | 复用随包 `libmpv-2.dll` 内置的 FFmpeg 解码能力，不再依赖外部 ffmpeg 可执行文件；Android 阶段改为平台/服务端缩略图 |
| Windows 集成 | `windows` crate + Rune 原生能力 | Shell COM 缩略图、回收站、自然排序、默认程序打开、置顶激活；拖放/文件对话框/右键菜单/窗口位置记忆优先用 Rune 内置 API；全部封装在 `frameshelf-platform-win` |
| 远端与移动端（后续 Phase 6） | `frameshelf-core` 的本地/远端数据源抽象 + 桌面端内嵌局域网服务 | 预留 `LibraryBackend` / `MediaSource` 抽象、可序列化协议模型、响应式 UI；本期不实现，详见 2.5 |
| 打包与更新 | **源码构建 + 便携输出目录**（主要方式） | 一键脚本 `scripts/build.ps1` 输出 `dist/FrameShelf/`（含主程序、`libmpv-2.dll` 等原生 DLL、`licenses/`、`THIRD_PARTY_NOTICES.md` 等）；更新 = 拉取新源码/tag 后重新构建并运行构建产物（用户资源库与 `%LOCALAPPDATA%\FrameShelf\settings.json` 不变）；另可打 zip 分发；MSIX/安装器非必需，未来可加 |
| 许可证 | **GPLv2+（GPL-2.0-or-later）** | 项目自身按 GPL-2.0-or-later；随第三方预编译 libmpv 分发时组合作品按 GPLv3 条款分发；仍需提供源码与第三方许可声明 |

> 原先 Tauri 方案中的 WebView2、TypeScript/Vue/Vite、Pinia、`ts-rs` IPC 类型、自定义 URI 协议、`tauri-plugin-dialog`、Playwright、WebView2 运行时依赖全部移除。

### 2.2 仓库结构

现有 WPF 代码作为参照与回归基线整体归档到 `legacy/wpf/`（归档前提交打 tag `v0.1-wpf`，必要时在独立分支维护）；仓库根目录完全留给 Rust workspace，不再保留 C# 构建入口：

```text
FrameShelf/
├─ Cargo.toml                     # workspace + Rune git pin + [patch.crates-io] 对齐
├─ .rune-pin.json                 # 固定 Rune revision 与 patch 列表（rune check 校验）
├─ LICENSE                        # GPLv2 许可证全文（项目为 GPL-2.0-or-later）
├─ THIRD_PARTY_NOTICES.md         # 第三方组件许可、版本、源码获取方式与署名
├─ licenses/                      # 随包分发的第三方许可证文本（mpv / FFmpeg / 其他）
├─ scripts/
│  ├─ build.ps1                   # 一键构建并组装 dist/FrameShelf/
│  ├─ run.ps1                     # 运行 dist/FrameShelf/ 构建产物
│  ├─ fetch-libmpv.ps1            # 下载并校验固定版本的第三方预编译 libmpv（暂存到 target/libmpv/）
│  └─ package-sources.ps1         # 归档第三方对应源码与构建脚本（GPL 合规）
├─ third_party/
│  ├─ README.md                   # 预编译 libmpv 的来源、获取与升级说明
│  ├─ versions.lock               # 预编译包归档与包内文件的 SHA-256、mpv / FFmpeg commit、构建参数
│  └─ libmpv-dependencies.md      # 预编译包静态链接的第三方依赖清单（含未固定版本项）
├─ crates/
│  ├─ frameshelf-core/            # 纯 Rust，无 UI / 无平台依赖
│  │  ├─ src/models/              # MediaRecord / Library / Tag / MediaMetadata / Query ...
│  │  ├─ src/rules/               # BatchRenameRules / FolderTreeRules / DuplicateScanRules
│  │  │                           # TagGroupRules / RevealRules / WindowSizeRules / ThumbnailFingerprint
│  │  ├─ src/store/               # SqliteLibraryStore：schema、迁移、串行工作线程
│  │  ├─ src/services/            # LibraryService / ImportService / LibraryOrganizer
│  │  │                           # DuplicateScanService / MetadataIndexer / VideoDurationReader
│  │  │                           # ThumbnailService / ThumbnailCache / AppSettings
│  │  └─ src/traits.rs            # Shell/播放/平台能力接口
│  ├─ frameshelf-media/           # 多媒体依赖封装
│  │  ├─ src/mpv.rs               # libmpv C API 薄 FFI、Player 状态机、属性观察与事件桥接
│  │  ├─ src/mediainfo.rs         # MediaInfo C API 绑定
│  │  ├─ src/image.rs             # skia-safe 静态图/动图解码与缩放、RGBA 输出
│  │  ├─ src/mpv_thumbnail.rs     # libmpv 视频截帧缩略图生成器
│  ├─ frameshelf-platform-win/    # Windows 原生能力
│  │  ├─ src/shell_thumbnails.rs  # IShellItemImageFactory（专用 STA 线程，RGBA 输出）
│  │  ├─ src/recycle_bin.rs       # IFileOperation / SHFileOperation 移入回收站
│  │  ├─ src/natural_sort.rs      # StrCmpLogicalW
│  │  ├─ src/shell_open.rs        # 默认程序打开 / 资源管理器定位
│  │  └─ src/window.rs            # 置顶激活等窗口辅助（如 Rune API 不足）
│  ├─ frameshelf-ui/              # Rune 界面层
│  │  ├─ src/app_state.rs         # 全局 AppState（资源库、浏览、预览、标签、对话框...）
│  │  ├─ src/theme.rs             # Theme.xaml → Rune 主题 token / rune-kit Kit
│  │  ├─ src/components/          # 缩略图卡片、星级评分、标签块、树节点、分组行、进度条等
│  │  ├─ src/views/               # 主窗口：工具栏、三栏（文件夹树/标签、浏览、预览/详情）、状态栏
│  │  ├─ src/dialogs/             # 新建资源库、导入、移动、添加标签、查重结果、文本输入、评分备注
│  │  └─ src/shortcuts.rs         # 键盘路由（浏览/预览/输入焦点上下文）
│  └─ frameshelf-app/             # 可执行入口：AppSpec、窗口注册、后台任务接线、CLI 参数
├─ tests/
│  ├─ fixtures/                   # 旧版生成的最小资源库夹具、settings.json 夹具
│  └─ ui/                         # Rune headless 集成测试（点击/键盘/树断言/快照）
├─ spikes/                        # Phase 0 技术验证 demo（各自独立 Cargo workspace，验证后迁移或删除）
├─ docs/
│  ├─ REWRITE_CHECKLIST.md        # 功能等价验收清单（逐条可勾选）
│  ├─ DATA_COMPATIBILITY.md       # schema / library.json / settings.json 数据格式契约
│  ├─ RUNE_API_NOTES.md           # 固定 revision 与已核实的 Rune API 约定
│  └─ spikes/                     # 各技术验证的结论记录
└─ legacy/wpf/                    # 归档的 WPF 参考实现（tag v0.1-wpf）
   ├─ FrameShelf.sln
   ├─ Directory.Build.props
   ├─ Directory.Packages.props
   ├─ global.json
   ├─ src/FrameShelf.App/
   └─ tests/FrameShelf.App.Tests/
```

### 2.3 职责与状态边界

- **单进程、无 IPC**：Rune 视图函数直接读取 `AppState`，事件处理器直接 `&mut AppState`；不再需要命令清单、事件总线、TS 类型生成、JSON 序列化边界。
- **`frameshelf-core`**：模型、纯规则、SQLite 存储、文件/导入/整理/查重/缩略图/元数据服务；不依赖 Rune。
- **`frameshelf-ui`**：持有全部界面状态（当前选中、多选锚点、当前显示顺序、滚动位置、对话框状态、长任务进度、预览/播放状态），通过 `&mut AppState` 调用 core 服务。原 ViewModel 逻辑整体迁入此 crate。
- **后台任务**：长任务在 `rune::task::spawn`（一次性）或 `task::serve`（长期服务）中运行，完成后通过 `AppHandle::update` / `update_if` 回写 `AppState`；进度更新节流（约 50–100 ms）。查询类短任务可用 `rune::Latest<T>` 做 latest-wins 防抖。
- **高频值**：播放进度、时间文本、音量、滑块拖动、滚动位置、图片缩放/平移用 `Live<T>` / `LiveText` 或 `Tx::live_only()`，避免每秒数十次重建视图；缩略图网格与查重结果列表用 `El::virtual_rows` / `virtual_items` 只挂载可见行。
- **性能守则**（来自 Rune 文档）：`poll` 仅在可见状态变化时返回 `true`；非可视启动工作放 `App::on_ready`；重计算用 `Tracked` / `Selector` / `region` / `memo` 缩小失效范围；滚动列表缓存每行数据并在视图外完成 IO。
- **数据通道**：缩略图、原图、动图帧不再走协议/URL；后台解码为 RGBA 后写入 `Pixels`（固定 revision 提供 `Pixels::from_rgba` / `from_shared` / `from_rgba_gpu_only`，原计划的 `Pixels::replace` 在该 revision 不存在，需配合 `ImageCache` 或重新绑定）由 Rune 直接绘制。内存上限与 LRU 策略沿用旧版（约 300 张缩略图、动图 ≤300 帧 / 256 MB）。

### 2.4 关键技术方案

#### 界面框架与组件映射

- 视图：`fn view(s: &AppState, cx: &mut Cx<AppState>) -> El`，按区域拆分为独立视图函数与组件；显式 `.key(..)` 保持保留式身份，避免列表/对话框 key 冲突。
- `Theme.xaml`（978 行）中的颜色、字体、间距、边框、控件状态迁为 Rune 主题 token 与 `rune-kit` 的 `Kit`/`Palette` 覆盖；保持三栏比例模型（`leftColumnRatio` / `rightColumnRatio` / `leftTopRatio` / `rightTopRatio`），拖拽分隔线实时换算权重并持久化。
- 控件对应：
  - 文件夹树：`rune-kit` 的 `Tree` / `FileTree` 或自建树组件；默认折叠、图标/计数、展开状态刷新后保留、选中定位仅滚到可见（对应原 `TreeScroll.Center` 行为）。
  - 浏览网格：自建虚拟化卡片网格（基于 `El::virtual_rows` + CSS Grid 或网格布局），支持每行 2–10 个、Ctrl+滚轮缩放且保持顶部条目位置、方向键导航、Ctrl/Shift 多选、选中锚点、缺失文件样式、拖入高亮覆盖层。
  - 标签管理/标签选择器：折叠分组 + `TextInput` 过滤 + 复选列表；右键菜单用 `Tx::popup_menu`（Windows 原生弹出菜单）或自绘 popup。
  - 详情区：文本展示、星级按钮、标签块（可移除 ×）、评分备注按钮与 Tooltip（悬停显示内容）。
  - 查重结果窗口：虚拟化左右分栏（`SplitView` 或自建分隔拖拽），组标题折叠、行样式区分保留项/待移出项/预览中/多选；右栏复用预览组件。
- 多窗口：主窗口 + 查重窗口（内嵌第二个预览实例）用 `App::shared_window` 共享 `AppState`（自动脏标记同步）或按独立状态窗口 + 消息更新；其余弹窗优先用 `rune-kit::Dialog`（模态/非模态、固定底栏、可拖动头部、边角缩放）或 `SharedWindow`，并按旧版 `dialogSizes` 键值恢复尺寸并夹取到工作区。
- 主题/字体：中文界面文本保持原样；依赖 Rune 在 Windows 的 IME（IMM32）与中文文本排版能力，搜索框、重命名输入、标签输入、评分备注都要验证中文输入法与候选框位置。
- 键盘：用 `El::on_key` / `on_key_preview` / 焦点组与 `App::on_key` 复刻现有路由：输入框/下拉框聚焦时方向键归控件；预览/浏览区获得焦点时 ←/→ 快进 5 秒、↑/↓ 音量、[ / ] 倍速；F2、Delete、Ctrl+M、Ctrl+A、Enter、Space、Esc；滑块与下拉框不抢方向键焦点。
- 无障碍：Rune 自带 Windows UI Automation 桥；给主要控件补 `.role` / `.label` / `.key`，同时作为 headless 测试的稳定断言锚点。

#### 视频播放（libmpv 与 Rune `native_view`）

- 采用方案（已定）：使用 **libmpv**（第三方预编译 GPL 构建，随包分发单文件 `libmpv-2.dll`，FFmpeg 等依赖已静态链接在内），通过 Rune 的 `El::native_view` 在布局内承载应用自建的 HWND，并在初始化前设置 `wid=<hwnd>`、`vo=gpu-next`（或 `gpu`）+ `gpu-api=d3d11`、`hwdec=auto-safe`；关闭 mpv 自带输入与 OSD（`osc=no`、`osd-level=0`、`input-default-bindings=no`、`input-vo-keyboard=no`、`input-cursor=no` 等），由 Rune 统一处理键鼠与焦点。不使用 Rune 控件覆盖视频区域，控制条仍放在视频矩形之外，规避 airspace/命中测试问题。
- 播放状态机（沿用旧版语义）：
  - 选中视频只显示封面缩略图，不创建/加载 mpv；点击播放才 `loadfile` 并开始播放；`pause` 不释放播放占用；`stop` 卸载文件、释放占用并恢复封面；切换选中自动停止；关闭查重窗口时销毁第二个 `mpv_handle` 并释放文件句柄（保证随后重命名/移入回收站成功）。
  - 倍速：`speed` 属性（0.5×–2×），保持 `audio-pitch-correction=yes`（scaletempo2），播放中切换立即生效；选择持久化在 `playbackRate`。
  - 音量/静音：`volume`（映射到 mpv 0–100，`volume-max=100`）/`mute`；播放中调整通过事件/定时唤醒刷新 UI（进度读取用 `LiveText`/`Live` 节流，不重建整棵树）。
  - 慢盘适配：使用 `cache=yes` + `demuxer-readahead-secs`/`demuxer-max-bytes`/`cache-secs` 调整到约 3 秒预读语义，Phase 0 在机械硬盘上实测起播/拖动延迟。
  - 精确跳转：`seek <秒> absolute+exact`；进度条拖动可先用 keyframe seek 预览、释放时精确 seek；标记点击直接精确跳转。
  - 播放占用协调：`MediaPlaybackCoordinator` 继续在播放/暂停期间延后同文件缩略图生成与时长/元数据读取，仅停止、结束、出错或切换视频时释放。
- FFI 与线程模型：在 `frameshelf-media/mpv` 自建薄封装（直接 `libloading` 动态加载 `libmpv-2.dll` 或 `bindgen` 绑定；`client.h` 为 ISC，绑定无传染问题），每个播放器一个 `mpv_handle`（主预览 + 查重窗口各一）；专用线程循环 `mpv_wait_event`，通过 `mpv_observe_property` 观察 `time-pos`、`duration`、`pause`、`eof-reached`、`core-idle`、`paused-for-cache`、`track-list`、`video-out-params` 等属性；事件转成内部消息更新 `AppState`/`Live`；`END_FILE` 错误码映射为界面错误提示；实例销毁调用 `mpv_terminate_destroy` 确保线程/句柄回收。
- 不采用 `rune-media-av::Player` 作为主播放器，原因（已对照其源码确认）：
  - 格式：`Player::file` 文档仅承诺 `mp4/mov` 的 H.264/HEVC；Windows 后端走 Media Foundation，MKV/AVI/WMV/FLV/WebM/MPEG/TS/3GP/OGV 等是否可播依赖系统已装解码器（HEVC 还需额外扩展、Win10 N 版缺 Media Feature Pack），与 FrameShelf 的扩展名白名单不等价。
  - 倍速：`set_rate` 虽存在，但 Windows WASAPI 音频通路中只在 `rate ≈ 1.0` 时运行，非 1× 时音频流会淡出/断开，没有时间伸缩（保音调）实现；现有「0.5×–2× 变速不变调」无法满足。
  - 优点（原生 NV12 零拷贝合成、可覆盖 UI/圆角/裁剪、无 airspace、播放前静置零开销、headless 可按虚拟时钟解码出帧）值得保留关注，待上游补齐格式与变速能力后再评估；播放后端以 trait 抽象，便于将来切换。

#### 许可证与发布合规

- 项目许可证已确认为 **GPLv2+（GPL-2.0-or-later）**；仓库根 `LICENSE` 为 GPLv2 全文，源文件/README 标注 "or later"。
- 播放后端使用第三方预编译 libmpv：固定并记录提供方、归档与包内文件的 SHA-256、mpv / FFmpeg commit 与构建参数（`third_party/versions.lock`）；在 Release 中随附对应源码包（或同等有效的书面提供方式）以及 `licenses/`、`THIRD_PARTY_NOTICES.md`，关于页包含 mpv、FFmpeg 等署名与源码获取地址。
- **预编译带来的合规变化（需维护者确认）**：提供方的 FFmpeg 以 `--enable-gpl --enable-version3` 构建（未启用 `--enable-nonfree`），因此与 libmpv 组合后的作品按 **GPLv3** 条款分发；提供方没有固定全部静态依赖的 commit（见 `third_party/libmpv-dependencies.md`），这些依赖的对应源码只能以上游在构建日期前后的版本为准。若不能接受其中任何一条，需要改用固定依赖版本的自建构建或其他提供方。
- 其余依赖（Rune/MIT、Skia/BSD-3、rusqlite/MIT、MediaInfo 等）统一登记第三方许可以和文本；不复制 mpv/FFmpeg 内部源码到自有 crate，FFI 仅基于 ISC 的 `client.h` 声明。
- 编解码专利许可（H.264/HEVC/AAC 等）与开源许可证独立，若面向商业分发需另行评估。

#### 图片与动图预览

- 静态图：后台用 `skia-safe` 按面板尺寸降采样解码（长边 ≤ 4096、EXIF 方向校正）得到 RGBA，写入 `Pixels`；前端/视图用圆角裁剪容器 + `Live<f32>` 缩放/平移（最大 8 倍）绘制，双击在适应与原始尺寸间切换，拖动用 `El::on_drag` + `Tx::live_only()` 避免重建整棵树。
- 动图：后台用 `skia-safe` SKCodec 逐帧解码并按 disposal 方式合成完整帧（复刻 `AnimatedImage.cs` 语义），限制 300 帧 / 256 MB / 长边 2048，超限降分辨率或截断；帧间隔 <20 ms 按 100 ms；用 `poll` + `tx.wake_after` 或定时器按帧间隔切换 `Pixels`，支持暂停/继续、循环次数、切换选中/关闭时释放。避免每帧重建视图或复制整棵树。

#### 缩略图与元数据

- 流水线顺序不变：缓存命中（检查 mtime）→ Windows Shell（专用 STA 线程、`SIIGBF_THUMBNAILONLY`、30s 超时，`HBITMAP` 读回 RGBA）→ libmpv 截帧（视频）/ Skia 缩放（图片）→ 占位图。全局串行生成，目标文件正在播放时延后。
- 缓存路径、文件格式（`.frameshelf/thumbnails/<id>.jpg`）、LRU 访问时间写文件、上限清理（降至 90%）保持一致，旧缓存可直接复用。
- 加载调度：虚拟化网格只对可见卡片请求；后台计算/写缓存后通过 `AppHandle::update_if` 把 RGBA 写入对应 `Pixels`；保留约 300 张的 LRU 与取消/过期请求丢弃逻辑。
- MediaInfo 绑定 C API（与 NuGet 随附的原生库同源），保持 `MediaInfoMetadataService` / `VideoDurationReader` 语义：读到但无时长写空行、文件缺失不写行、图片兜底用 Skia 读宽高；后台索引批次 24、id 游标、只读当前文件夹视频、读取让位于播放占用。

#### 数据库与兼容性

- 沿用现有 SQLite schema、`library_info` 版本号与迁移路径；`rusqlite` 参数化 SQL，WAL + 外键；所有访问经单一 worker 串行执行（通道 + 专用阻塞线程），不在 UI 线程做磁盘/SQL。
- `library.json`、`settings.json` 字段名与结构不变（JSON camelCase 逐字段对齐，含旧字段 `leftColumnWidth` 等换算逻辑）。
- 兼容性测试夹具：用当前 WPF 版本生成一个小型资源库（含文件夹、标签分组、标记、评分、缩略图）提交到 `tests/fixtures/`；由新版打开并读取全部字段与清单一致，写入结果遵循 `docs/DATA_COMPATIBILITY.md` 契约（不要求旧版回读）。

#### Windows 原生能力与 Rune 内置能力

- 拖放导入：用 Rune 的 `El::on_drop_files` / `El::accepts_drag` / `El::on_drop_hover` 实现浏览区投放区域（`BrowseDropRules` 过滤规则不变）；验证「Drop 事件立即返回让来源窗口拖放结束 → 下一轮消息将主窗口提到最上层并打开导入窗口」的时序；提升窗口用 Rune `WindowHandle` 提供的窗口控制能力，不足时用 `windows` crate `SetWindowPos` / `SetForegroundWindow` 补充。
- 文件/文件夹选择：`Tx::open_files` / `Tx::open_folder`（native file dialog，非阻塞）；默认程序打开：`Tx::open_path` 或 `ShellExecuteW`。
- 弹窗/窗口几何：使用 Rune 的 `App::on_placement` / `window_placement` 或读取旧版 `settings.json` 的 `dialogSizes`，逻辑点/物理像素换算在 Windows 上按 Rune 约定处理；工作区夹取规则沿用 `WindowSizeRules`。
- 回收站：`windows` crate 调 `IFileOperation`（`FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI`）或 `SHFileOperationW`，复刻失败/缺失/占用语义。
- 自然排序：`StrCmpLogicalW`；保留名称与非法字符校验规则原样迁移。
- 树定位滚动、分栏比例、弹窗居中/尺寸记忆、选中与滚动保持等交互细节逐条对照 `docs/ARCHITECTURE.md`。

### 2.5 后续平台演进：Android 与局域网资源访问（架构预留，Phase 6 实施）

当前阶段只交付 Windows，但以下约束从现在开始遵守，避免后续推倒重来：

- **Crate 边界**：`frameshelf-core` 不依赖 Windows/Rune 平台 API；平台能力通过 traits + 平台 crate（`frameshelf-platform-win`，后续 `frameshelf-platform-android`）；UI 层 `frameshelf-ui` 只依赖 `frameshelf-core` 抽象，不直接假设文件都在本地或窗口一定为桌面尺寸。
- **数据源抽象**：浏览/预览/查重等通过 `LibraryBackend`（本地 SQLite/文件系统实现；后续远端实现）访问媒体、缩略图、元数据、标签/评分/标记；`MediaSource` 同时支持本地路径与 `http(s)` 远程 URL，便于 libmpv 直接播放服务端流。
- **协议模型可序列化**：分页查询条件/结果、媒体详情、缩略图标识、进度标记、标签/评分更新等核心结构使用 `serde` 可序列化，避免后续为网络层重写模型；SQLite 访问集中在存储层，UI 不拼 SQL。
- **桌面端局域网服务（后续）**：桌面应用内嵌后台服务（如 `axum` / HTTP）：资源库查询 API、缩略图与原图/视频流（HTTP Range，支持 libmpv 远程播放与拖动 seek）、事件/修订号同步；配对码 + 长期 token 鉴权，可选 TLS，仅监听局域网，端口可配置，配合 mDNS/UDP 广播发现；同步权限模型（至少先支持只读浏览/播放，再考虑标签/评分/标记等写操作）。
- **Android 端（后续）**：Rune 支持 Android（`rune android build`），复用 `frameshelf-ui` 并适配触控与窄屏布局；本地媒体通过 Android 平台实现（SAF/MediaStore/缩略图与元数据生成），视频经 libmpv Android 封装显示；远程模式作为上述局域网服务的客户端，并缓存缩略图/元数据/SQLite 索引以改善体验。
- **当前阶段交付物**：以上仅需落实 trait 边界、可序列化模型与 responsive 布局意识；不写网络代码、不引入服务端依赖，不纳入 Windows 等价验收。Phase 6 单独立项（预估 6–10 人周，视远程只读/可写范围与 Android 适配深度浮动）。

---

## 3. 分阶段计划

按 1 名熟悉 Rust 的开发者全职估算，给出区间（括号内为可并行说明）。

### Phase 0 — 规格冻结、Rune 脚手架与技术验证（2–3 周）

**目标**：消除全部技术不确定性，冻结 Rune 版本、数据兼容与界面方案。

- 阅读 Rune 文档与示例（`examples/hello`、`todo`、`settings`、`drop-files`、`electron-port`、`video-player`、`kit-gallery`），确认当前 pin revision；初始化项目：`rune new`（或手工 workspace）+ `rune doctor` + `.rune-pin.json` + CI 执行 `rune check`、`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`、headless 冒烟。
- 确认 Windows 工具链使用 MSVC（`x86_64-pc-windows-msvc`）；Rune 依赖直接从 GitHub 按固定 revision 拉取（可在 CI 缓存 `CARGO_HOME`/vendor 加速，非必需）。
- 固定第三方预编译 libmpv：`third_party/versions.lock` 记录提供方、归档与包内文件的 SHA-256、mpv / FFmpeg commit 与构建参数；`scripts/fetch-libmpv.ps1` 下载、校验并暂存到 `target/libmpv/`；`third_party/libmpv-dependencies.md` 列出预编译包静态链接的依赖及其固定情况。同时搭好许可证材料骨架：`THIRD_PARTY_NOTICES.md`、`licenses/`、`scripts/package-sources.ps1` 源码包归档脚本与发布检查清单。
- 把 `README.md` / `docs/ARCHITECTURE.md` 功能清单转成可勾选的验收清单（`docs/REWRITE_CHECKLIST.md`）。
- 技术 Spike（每项有可运行 demo 与结论记录）：demo 放在 `spikes/<name>/`（各自独立 Cargo workspace，不加入根 workspace，避免互相阻塞），结论记录在 `docs/spikes/<name>.md`；验证通过后把值得保留的代码迁入 `crates/`，其余在 Phase 1 开始前清理。
  1. **Rune 基础 UI 能力**：三栏/分隔拖拽（`SplitView` 或自建 Grid）、虚拟化缩略图网格（`virtual_rows` + 异步 `Pixels` 加载 + LRU）、模态与多窗口弹窗、中文 `TextInput`（IME 候选与重命名/搜索）、右键菜单、快捷键路由；建一个“假浏览界面”验证帧率/内存。
  2. **视频嵌入**：`El::native_view` 嵌子 HWND 给 libmpv（`wid`，关闭 mpv 输入/OSD），完成播放/暂停/停止/跳转/精确 seek/0.5×–2× 保音调倍速/音量/静音；验证格式白名单全量样本、移动缩放、DPI、滚动/裁剪、多播放器（查重窗口）与焦点；确认 Rune 侧弹出菜单/下拉框不会与视频区域重叠或穿透；验证 `stop`/切换/销毁后文件句柄及时释放；在慢速磁盘上标定 `cache`/readahead 参数。`rune-media-av::Player` 不作为候选。
  3. **Shell 缩略图**：`IShellItemImageFactory` 在专用 STA 线程调用，图片与视频都能拿到缩略图并转 RGBA；失败可识别。
  4. **图片/动图预览**：静态图缩放平移、GIF/WebP 动图逐帧切换与暂停/继续、`Pixels` 内存与帧率表现。
  5. **拖放与时序**：资源管理器拖入文件/文件夹，验证 Drop 后提主窗口到最上层并打开导入窗口；必要时补 Win32 兜底。
  6. **MediaInfo FFI**、**回收站**、**构建/发布流程**：最小编译调用通过；`scripts/fetch-libmpv.ps1` 取得固定版本的预编译 libmpv；`scripts/build.ps1` 一键产出 `dist/FrameShelf/` 便携目录（主程序 + libmpv DLL + MediaInfo + 许可/声明文件），从干净环境直接运行验证；确认 MSVC 运行库依赖处理（静态 CRT 或随附 VC Runtime）；验证 `git pull` + 重新构建的更新路径与用户数据保留；`rune bundle` 作为可选打包能力记录结论。
  7. **Headless 测试能力**：`Runtime` 驱动点击/键盘、`--tree` / `--snap` 断言、生成截图；确定 UI 回归测试写法。
- 产出：数据格式契约文档（schema / settings 字段清单）、`AppState` 与组件边界设计（初稿）、Rune API 使用约定（`key` 命名、`Live`/`Tracked`/`memo` 使用规范）、libmpv 配置基线与播放行为对照表、Spike 结论与备选方案。

> **进度（2026-12-19）**：Rune 已固定到 `60cc4d6173295bc40ed772d48fe60587ee4b1669`（`.rune-pin.json`，该 revision 不需要 `[patch.crates-io]`；`native-file-dialog` feature 已在根 `Cargo.toml` 启用），根 workspace 的最小窗口与 headless 冒烟测试通过；`docs/REWRITE_CHECKLIST.md`、`docs/DATA_COMPATIBILITY.md`、`docs/RUNE_API_NOTES.md`、`docs/APP_STATE_DESIGN.md` 已产出；Spike 1–7 均有可行方案，demo 在 `spikes/`，结论记录在 `docs/spikes/`，状态一览见 `spikes/README.md`。未关闭项：libmpv 已改为使用第三方预编译版本（见 `third_party/README.md`），预编译带来的 GPLv3 与依赖未固定问题见 2.4；各 spike 的需人工验证项（真实 IME 候选框、explorer 拖放、倍速听感、运行时 DPI、慢盘）列在各自结论文档。

**退出门禁**：Spike 1–7 全部有明确可行方案（或备选已选定）；若 Rune 在关键项（视频嵌入、中文 IME、虚拟化网格、拖放时序）存在无法绕过的缺陷，先评估补丁/替代方案，再决定是否继续。

### Phase 1 — 核心模型、规则与存储（3–4 周）

对应旧代码：`Models/`、`Models/*Rules.cs`、`ViewModels/*Rules.cs`、`Services/SqliteLibraryStore.cs`、`LibraryService`、`AppSettingsService`、`FolderScanner`。

- 移植全部模型与纯规则：`BatchRenameRules`、`FolderTreeRules`、`DuplicateScanRules`、`TagGroupRules`、`RevealRules`、`WindowSizeRules`、`MetadataIndexRules`、`BrowseDropRules`、`MediaFormats`、`RatingNoteRules`、`ThumbnailFingerprint`。
- SQLite 存储与迁移（含媒体查询：文件夹/标签/评分/搜索/排序/随机、时长查询、标记、标签分组、文件夹手动顺序）。
- 设置服务：`settings.json` 读写、旧字段换算、默认值与边界处理。
- 资源库创建/打开/最近列表。
- 移植对应单元测试（预计 ~180–220 个），新增旧库夹具读取兼容测试。

**退出门禁**：旧版资源库夹具可完整读取且字段一致；规则与存储测试全绿。

> **进度（2026-12-19）**：Phase 1 完成，退出门禁满足。`frameshelf-core` 已包含领域模型（`src/models/` 19 个模块）、纯规则（`src/rules/` 16 个模块）、SQLite 存储层（`src/store/` 与 `traits::LibraryBackend`）、设置服务、资源库服务与文件夹扫描（`src/services/`）；388 个单元测试与 2 个旧库夹具兼容性测试（`crates/frameshelf-core/tests/legacy_library_compat.rs`，两份夹具逐表逐字段与清单一致）全绿，clippy 与 fmt 通过。旧库夹具由 `legacy/wpf/tests/FrameShelf.FixtureGen/` 生成。已知偏差：自然排序与标签排序的 Windows 正式实现待 `frameshelf-platform-win` 注入；`.frameshelf` 隐藏属性由平台层设置；`library.json` 与 `settings.json` 的中文按 UTF-8 原样写入（旧版转义为 `\uXXXX`，JSON 语义相同）；`open` 只校验清单，数据库在 `open_store` 时打开并迁移。

### Phase 2 — 业务服务移植（4–5 周，可与 Phase 3 界面并行）

对应旧代码：`ImportService`、`LibraryOrganizer`、`ThumbnailService/Cache/Loader`、`ShellThumbnailGenerator`、`FfmpegThumbnailGenerator`、`SkiaImageThumbnailGenerator`、`MediaInfoMetadataService`、`MetadataIndexer`、`VideoDurationReader`、`DuplicateScanService`、`MediaPlaybackCoordinator`。

- 导入：三种方式、冲突/重复规则、进度取消、空目录清理、事务批量入库。
- 整理：新建/重命名/删除文件夹、移动、单个/批量重命名、顶层手动排序、回收站、丢失文件检查。
- 缩略图全流水线 + 缓存上限 + 串行化 + 播放占用延后。
- 元数据与后台时长索引（只读当前文件夹、批次 24、id 游标、空行语义、与查重共用读取实现）。
- 查重服务四步流程（补齐时长、查询过滤、dHash、两级分组）及手动分组规则。
- 移植对应服务/ViewModel 规则测试（预计 ~200 个），补齐临时目录集成测试。

**退出门禁**：核心服务层可在无 UI 情况下通过 Rust 测试完整跑通导入 → 浏览查询 → 重命名 → 查重 → 移出流程。

> **进度（2026-12-19）**：Phase 2 完成，退出门禁满足。`frameshelf-core`：平台能力抽象（`traits` 中的 `RecycleBin`、`ThumbnailGenerator`、`ThumbnailProvider`、`MetadataReader`、`ThumbnailFingerprinter`）、`CancelToken`、播放占用协调器、导入、整理、缩略图服务与缓存、后台时长索引、查重服务（含手动分组规则），585 个单元测试通过；`frameshelf-platform-win`：回收站、Shell 缩略图、自然排序、默认程序打开与定位，22 个测试通过；`frameshelf-media`：MediaInfo 读取、Skia 图片缩略图、ffmpeg 截帧、画面指纹，25 个测试通过。端到端流程（导入 → 浏览查询 → 重命名 → 查重 → 移出）有两组测试：`crates/frameshelf-core/tests/phase2_flow.rs`（平台能力用假实现）与 `crates/frameshelf-app/tests/phase2_real_flow.rs`（真实 Shell / Skia / ffmpeg / MediaInfo / 回收站，缺 ffmpeg 或 MediaInfo DLL 时跳过），均通过。已知限制：Skia 预编译库不含 WebP 解码器；自然排序与标签排序的 Windows 正式实现由平台 crate 提供；真实流程测试会把临时文件送入本机回收站。

### Phase 3 — Rune 界面与交互（5–6 周）

- `frameshelf-app`：`AppSpec`、主窗口与次窗口注册、`on_ready` 启动流程（最近资源库）、后台任务接线、`--library` 命令行参数、单实例/窗口激活、退出时释放播放器。
- `frameshelf-ui`：
  - 主题 token 与通用组件（按钮、输入框、下拉框、复选、滑块、树行、卡片、星级、标签块、进度条、对话框骨架）。
  - 主窗口三栏 + 上下区域：分隔拖拽与比例持久化、最小尺寸约束、窗口尺寸恢复、工具栏、状态栏与长任务进度。
  - 文件夹树、标签管理、浏览区虚拟化网格（缩放、搜索、排序/筛选、选择与键盘导航、拖入覆盖层）。
  - 预览区：静态图画布、动图播放、视频画面嵌槽与控制条、进度标记条、倍速/音量/静音。
  - 详情区：元数据展示、标签块、评分、评分备注、定位文件夹。
  - 全部弹窗：新建资源库、导入媒体、移动到、添加标签、标签选择器、查重结果（含左栏分组列表、右栏预览、手动合并交互、保留/移出配色）、文本输入、评分备注、启动空状态。
- 把原 ViewModel 中的状态机与交互规则（选择、批量重命名显示顺序、查重手动合并、筛选状态、文件夹展开保持等）迁入 `frameshelf-ui` 并补单元测试。
- 为关键界面建立 Rune headless 测试：元素树断言（`key`/`role`/文本）、脚本化点击/键盘/输入、必要时快照 PNG；建立组件示例/场景便于调样式。

**退出门禁**：UI 可在测试资源库上完成浏览、预览、标签评分、导入、移动/重命名、查重全流程手测通过；关键交互有 headless 测试回归。

> **进度（2026-12-19）**：Phase 3 界面主体完成。`frameshelf-ui` 已实现完整 `AppState`（资源库会话、文件夹树、标签字典、浏览查询/选择/排序/筛选、详情/评分/标签/备注、预览状态机、进度、弹窗、查重窗口）与 Rune 视图：工具栏/状态栏、三栏与四条可拖拽分隔线（`ColumnRatios` 持久化）、文件夹树（排序/置顶/文件夹 CRUD）、标签管理与标签选择器、虚拟化缩略图网格（异步 LRU 300 缓存、缺失样式、拖放过滤与延迟打开导入窗）、详情两列信息、评分/评分备注/标签块、视频封面与播放状态机（`play/pause/stop/seek/speed/volume/mute`、0.5×–2× 档位、快捷键、进度标记）、图片预览与静态图加载、全部弹窗（新建资源库、导入、移动到、标签选择、文本输入、评分备注、确认/错误）以及共享 `AppState` 的查重第二窗口（阶段进度、容差重分组、画面二级分组、手动合并/设为保留/取消合并、定位与移出）。`frameshelf-app` 已接入真实 Shell/ffmpeg/Skia/MediaInfo/回收站/设置服务、`--library` 参数、最近资源库启动与 `poll` 后台回写。`frameshelf-ui` 8 个纯规则/缓存单元测试与 `frameshelf-app` 11 个 Rune headless 集成测试（+ 冒烟测试）全绿。以下条目留待 Phase 4 打磨：libmpv 实际画面/音频与第二播放器生命周期（当前视频区为占位状态机）、动图逐帧播放与图片缩放/平移手势、真实工作区多显示器窗口位置恢复、单实例激活、树定位自动滚动细节及普通滚轮逐行滚动。另：旧版夹具中两个空目录（`10月`、`待整理`）在仓库中补了 `.gitkeep` 以免克隆后缺失。

### Phase 4 — 预览播放与系统集成打磨（2–3 周）

- libmpv 封装与状态机完整化：`loadfile`/`stop`/`pause`/`seek`/`speed`/`volume`/`mute` 下发与 `mpv_observe_property` 事件映射、`END_FILE` 错误处理、资源释放与第二播放器生命周期、`native_view` 几何/可见性/焦点同步、停止/切换后文件句柄释放验证。
- 动图解码性能与内存优化（按需加载帧、切换快速释放、避免每帧重建视图）。
- 拖放时序、置顶激活、默认程序打开、树定位滚动、对话框尺寸/居中、焦点与快捷键冲突处理（滑块/下拉框不抢焦点等历史问题逐一复测）。
- 机械硬盘 IO 调度复测：数据库串行、缩略图串行、索引批间隔、播放占用延后、打开资源库不阻塞 UI、列表滚动不触发多余提交。
- 启动与静置性能：`on_ready` 延迟非可视工作、`App::on_placement` 记忆窗口、首帧 CPU-first 表现、空闲零重绘（`poll` 返回 false）。

**退出门禁**：`docs/ARCHITECTURE.md` 中记录的交互边界与历史修复点逐条回归通过。

> **进度（2026-12-19）**：Phase 4 主体接线完成。`frameshelf-media::mpv` 已实现 libmpv 动态加载、固定基线选项（`gpu-next` / `d3d11` / `auto-safe`、关闭输入与 OSD、`audio-pitch-correction=yes`、约 3 秒缓存基线）、专用 `mpv_wait_event` 事件线程与 `mpv_observe_property`（`time-pos`/`duration`/`pause`/`eof-reached`/`core-idle`/`paused-for-cache`/`track-list`/`video-out-params`）、`END_FILE` 错误映射和幂等 `mpv_terminate_destroy`；`frameshelf-app` 通过 `frameshelf-ui` 的 `PlaybackBackend`/`PlaybackController` 接入 `NativeView` 容器、应用子 HWND 与真实 `MpvPlayer`；主预览与查重第二窗口各自持有播放器，支持播放/暂停/停止/精确 seek/倍速/音量/静音、播放占用租约、结束/出错释放、切换与关窗销毁第二播放器；所有文件操作（重命名/移动/移出/删除文件夹）前先停播。动图已用 Skia 显式 disposal 合成实现（300 帧 / 256 MB / 长边 2048、帧间隔 <20 ms 按 100 ms、循环次数、暂停/继续、切走释放），静态图补充 EXIF 方向校正、滚轮缩放、拖动平移与双击切换适应/原始尺寸。系统集成补齐：`on_placement` 窗口位置/尺寸/最大化持久化、单实例互斥与已有窗口激活、拖放延迟下一轮置顶激活后打开导入窗、定位文件夹与「移动到」初始行滚动请求、浏览区普通滚轮每格一行与触控板精确增量累积。`frameshelf-media` 31 个测试、`frameshelf-platform-win` 23 个测试与新增 `phase4_ui.rs` 7 个 headless 测试（真实播放后端用假实现验证状态机/第二播放器生命周期，动图/缩放/滚轮/窗口位置）全绿，clippy/fmt 通过。仍需人工回归（当前环境无法自动验证）：真实窗口内 libmpv 画面/音频、倍速保音调听感、多显示器 DPI/焦点/IME、Explorer 拖放与机械硬盘缓存延迟；WebP/AVIF 动图仍受 `skia-safe` 预编译解码器限制；10k+ 性能基准与打包发布留待 Phase 5。

### Phase 5 — 测试补齐、兼容性验证与发布（3–4 周）

- 迁移剩余测试（目标：原测试迁移率 ≥ 90%，无法直接迁移的测试以 headless UI 测试 + 手工清单替代并记录原因）。
- 兼容性（单向）：旧版创建资源库 → 新版打开、读取并修改（不要求旧版回读新版改动）；旧版 `settings.json` 直接读取；旧版缩略图缓存复用。
- UI 自动化：Rune headless 场景覆盖启动、打开资源库、浏览筛选、批量重命名规则、查重分组与手动合并、导入对话框校验、快捷键路由；原生拖放/文件对话框/libmpv 实际画面与音频保留人工回归脚本。
- 性能基准：10k+ 媒体库打开、滚动、筛选、查重耗时与内存对比旧版（允许 ±20%，不应明显回退）；检查普通 GPU 与仅有软件渲染（CpuPainter/WARP）环境的可用性。
- 打包发布：提供 `scripts/build.ps1`（一键构建并组装 `dist/FrameShelf/`，包含主程序、`libmpv-2.dll` 及所需 FFmpeg/依赖 DLL、MediaInfo 原生库、`LICENSE`、`licenses/`、`THIRD_PARTY_NOTICES.md`、对应 mpv/FFmpeg 源码包与构建说明、版本信息）与 `scripts/run.ps1`；原生 DLL 由 `scripts/fetch-libmpv.ps1` 按 `third_party/versions.lock` 下载并校验第三方预编译包，源码包由 `scripts/package-sources.ps1` 按同版本生成；更新流程为 `git pull`（或切换 tag）后重新执行构建脚本并运行构建产物，用户资源库与 `%LOCALAPPDATA%` 配置保持不变；另可提供便携 zip 作为分发产物；图标与版本信息；视频缩略图兜底已改用 libmpv 截帧，不再需要外部 ffmpeg；验证 `rune_notify::adopt`/`__COMPAT_LAYER` 等打包注意事项（如用到通知/启动器）；MSIX/安装器留作后续可选。
- 在副本资源库上 dogfood 一段时间，修复回归后切换默认版本，归档 WPF 代码。

**退出门禁**：便携构建目录（`dist/FrameShelf/`）在干净环境直接运行；更新路径（拉取源码/标签后重新构建）验证通过；验收清单 100% 勾选或遗留项有明确说明。

> **进度（2026-12-19）**：Phase 5 启动。测试迁移报告落地（`docs/TEST_MIGRATION.md`，552 个旧版用例中 548 个迁移/等价覆盖，`BackgroundWorkTests` 4 项以无头流程与人工清单替代）；新增 `legacy_fixture_thumbnail_cache_is_reused_without_generating` 集成测试，确认两份旧版夹具的 `.frameshelf/thumbnails/<id>.jpg` 被 `ThumbnailService` 直接复用且不调用生成器。其余兼容性（新版读旧版的设置/迁移/版本拒绝复核，不要求旧版读新版改动）、性能基准、打包发布与 dogfood 待继续。**兼容策略调整（2026-12-20）**：旧版兼容改为最简单模式——仅尝试读取旧版资源库/设置，读取失败时弹窗提示并把旧数据丢弃（`.frameshelf` 改名 `.frameshelf.discarded`、旧 settings 改名 `.bad`），随后按新版格式重新创建资源库/使用默认设置；由更新版本创建的库仍明确拒绝且不丢弃。**CI 与打包验证（2026-12-20）**：曾增加 `fetch-libmpv.ps1`、`build.ps1 -AllowIncomplete` 与 `scripts/verify-release.ps1`（许可证材料/版本/DLL 哈希检查）到 CI，后按维护者要求删除 GitHub Actions 工作流，这些脚本保留供本地/发布前手动执行；本地已用 `build.ps1 -MediaInfoDir target/mediainfo` 成功组装 `dist/FrameShelf/`（含 `frameshelf.exe`、`libmpv-2.dll`、`libmediainfo.dll`、LICENSE、licenses/、THIRD_PARTY_NOTICES.md），`dist/sources/` 源码包与干净环境/性能/dogfood 仍待完成。**P5-09 进度（2026-12-20）**：补充 headless 测试覆盖「定位到文件夹」与「标签选择器搜索/分组展开/空结果」。**P5-13/P5-14 进度（2026-12-20）**：`build.ps1` 现在同时复制 MediaInfo 依赖 DLL（`libcrypto-4-x64.dll`、`brotli*.dll`、`libcurl`/`libssl`/`libssh2`）；`verify-release.ps1` 校验 `libcrypto-4-x64.dll`；已运行 `package-sources.ps1` 生成 `dist/sources/`（三份源码归档 SHA-256 校验通过），全量 `verify-release.ps1` 通过。**P5-18 进度（2026-12-20）**：嵌入应用图标与版本资源（`build.rs` + `app.rc`），新增工具栏「关于」弹窗（版本、GPL-2.0-or-later、mpv/FFmpeg 等第三方署名与源码地址）及 headless 测试。**P5-17 进度（2026-12-20）**：`THIRD_PARTY_NOTICES.md` 回填已核实依赖版本与许可证；`licenses/` 补充 MediaInfo / Skia / rusqlite / windows-rs / image / serde / serde_json / thiserror / libloading 许可原文及 SHA-256；`package-sources.ps1` 与 `build.ps1` 已同步新许可文件并通过 `verify-release.ps1`。仍待：Rune 传递依赖与 libmpv 静态依赖许可补录、维护者确认 GPLv3/静态依赖源码提供方式。**P5-12 进度（2026-12-20）**：新增 10k 媒体库基准示例 `benchmark_10k` 与 `scripts/benchmark-10k.ps1`，记录 Rust 核心层开库/查询/筛选/搜索/排序/文件夹聚合/查重分组耗时与峰值内存，结果归档到 `docs/PERFORMANCE.md` 与 `docs/PERFORMANCE_BASELINE_RUST.json`；WPF 对照与界面层实机/WARP 实测待补。**P5-09 完成（2026-12-20）**：补充 `--library` 参数解析单测与 headless 批量重命名显示顺序/随机排序/焦点归属场景，`phase3_ui` 15 个、`phase4_ui` 7 个与 `headless_smoke` 覆盖 P5-09 清单场景。剩余：干净环境实测与人工回归。**P5-11/P5-15/P5-17 收尾（2026-12-20）**：P5-11 真实中文输入法验证通过并记录于 `docs/IME_VERIFICATION.md`，修复默认 1320 宽窗口搜索框被工具栏压缩（工具栏换行 + 宽度断言）；P5-15 用 `scripts/verify-update-path.ps1` 完成旧构建→重建→新构建的两阶段验证，记录见 `docs/UPDATE_PATH_VERIFICATION.md`，资源库与 settings 保持可用；P5-17 补齐 `licenses/rust-dependencies/`（140 个 crate + manifest）与 `licenses/libmpv-static/`（87 项/102 文件 + manifest），`scripts/update-rust-licenses.ps1` 可重建 Rust 清单，`verify-release.ps1` 全量校验通过；维护者已确认按 GPLv3 组合作品条款分发，并确认接受不逐项固定/归档未固定静态依赖源码的现状（保留上游仓库地址与构建日期说明），P5-17 按带说明的残余风险关闭。**P5-13 完成（2026-12-20）**：`scripts/build.ps1` 改为 staging 原子替换 `dist/FrameShelf/`（不完整时退出 2 且保留旧包），构建前刷新 `dist/sources/` 并把 `sources/`（源码包、构建脚本、许可证、`SHA256SUMS`）打入便携目录；`scripts/package-sources.ps1` 复用已校验归档并原子替换；`scripts/verify-release.ps1` 校验包内 `sources/` 清单（377 项）；新增 `scripts/smoke-package.ps1` 经 `scripts/run.ps1` 启动并正常关闭隔离夹具资源库；全量校验、15 项 phase3_ui 测试与 `cargo fmt --check` 均通过。**P5-16 完成（2026-12-20）**：导入审计确认 `frameshelf.exe` 仅额外依赖 MSVC 运行库（`MSVCP140.dll`、`VCRUNTIME140.dll`、`VCRUNTIME140_1.dll`），其余为 Win10 2004+ 系统/UCRT DLL；`scripts/build.ps1` 自动复制 Visual Studio x64 VC Redist 三个运行库（支持 `-VCRuntimeDir`），`THIRD_PARTY_NOTICES.md`/`licenses/msvc-runtime/README.md` 与 `verify-release.ps1` 同步更新；新增 `-Zip` 产出 `dist/FrameShelf-0.1.0-win64.zip` + `.sha256`（约 102 MB，规范化早于 1980 的 ZIP 时间戳）和 `scripts/verify-clean-package.ps1`（解压 zip 后隔离 LOCALAPPDATA、仅系统 PATH 启动，验证运行库从包目录加载并正常退出）；真实干净 Win10/11 实机/虚拟机回归并入 P5-10。**P5-12 完成（2026-12-20）**：同机同 10k 数据集完成 Rust vs WPF 3 次中位数对照（`scripts/benchmark-wpf-10k.ps1` + `scripts/compare-performance.ps1`），全部指标通过 ±20% 门禁（耗时快 62.9%–88.0%，峰值内存 18.96 MB vs 70.90 MB）；新增 Rune 无头界面基准（`benchmark_ui_10k` + `scripts/benchmark-ui-10k.ps1`：加载 139.79 ms、首帧 26.60 ms、筛选 52.22 ms、滚动平均 1.50 ms / 最大 3.00 ms）；`CpuFirst::Auto` 的无独显/WARP 场景经 `verify-clean-package.ps1 -RendererMode cpu-only|warp` 验证通过，结果存档于 `docs/PERFORMANCE.md` 与 5 份 JSON。

### Phase 6（后续，不阻塞 Windows 交付）— Android 与局域网资源访问

Windows 版本稳定（完成 Phase 0–5 并 dogfood 通过）后单独立项：

- 桌面端资源库服务：查询/筛选/分页 API、缩略图与原图/视频流（HTTP Range、供 libmpv 远程播放与拖动 seek）、修订号增量同步、配对码+token 鉴权、mDNS/UDP 发现、端口设置与防火墙提示。
- 远端 `LibraryBackend` 客户端实现（Windows 先接入验证，Android 复用）+ 本地缓存（缩略图/元数据/索引）。
- Android 工程：`frameshelf-ui` 响应式与触控适配、平台 crate（文件访问/缩略图/元数据/回收站或删除语义）、libmpv Android 构建与显示宿主、`rune android build` 打包与权限配置。
- 安全与范围：默认只读浏览/播放优先，标签/评分/标记写操作按需开启；仅局域网内发现与连接，不暴露公网。

**退出门禁**：局域网设备可配对并稳定浏览、播放、拖动 seek 远程资源；Android 端可构建安装；写操作冲突/离线处理有明确规则。

---

## 4. 时间线（单人全职）

| 周 | 阶段 | 里程碑 |
| --- | --- | --- |
| W1–W3 | Phase 0 | Spike 通过（含 Rune 能力验证）、版本 pin 与契约冻结、脚手架和 headless 测试可用 |
| W4–W7 | Phase 1 | 核心规则 + 存储 + 旧库兼容测试通过 |
| W6–W11 | Phase 2（并行） | 服务层测试全绿，无 UI 流程可跑通 |
| W7–W13 | Phase 3（并行） | 界面全视图可用，主流程与 headless 关键测试通过 |
| W11–W15 | Phase 4 | 播放与系统集成回归清单通过 |
| W13–W19 | Phase 5 | 测试迁移、性能对比、打包、dogfood |

- **总计约 19–25 人周**（含约 20% 缓冲），即单人约 5–6 个月；2 人分工（1 人 core/media/platform，1 人 Rune UI）约 3–4 个月。该估算仅覆盖 **Windows 等价**；后续 Android + 局域网 Phase 6 另计（预估 6–10 人周）。
- 与 Tauri 方案相比：省去前端工程、IPC 序列化与 WebView2 分发（约省 1–2 周），但 Rune 为预发布框架，Phase 0 与框架适配/规避会多吃 1–2 周，整体工期基本持平、上限略高；换取的是更轻的原生单进程架构与更彻底的 Rust 化。

---

## 5. 风险与应对

| 风险 | 影响 | 应对 / 退路 |
| --- | --- | --- |
| **Rune 预发布、API 变动**（只能 pin `dev` revision，需同步 `[patch.crates-io]` 列表） | 升级困难、生态不稳定 | `.rune-pin.json` + `rune check` 锁死版本；只在必要时升级并单独排期；核心层与 UI 层严格解耦；保留 Git 历史与 vendor/mirror 方案 |
| **Rune 由 Anomaly 主控且不接受外部 PR**（社区贡献路径关闭） | 遇到框架缺陷只能等上游或自行 fork/规避 | Phase 0 暴露关键缺口并记录 issue；spike 阶段验证可规避性；关键能力封装在自有组件/适配层，避免散落调用；必要 fork 时保持 patch 集中管理 |
| `El::native_view` 嵌 libmpv HWND 的层级/焦点/DPI/裁剪问题 | 预览区不可用或体验差 | Phase 0 优先 Spike；退路：用 Rune 独立 owned 顶层窗口贴合预览矩形；再评估自绘纹理输出（成本高，不优先） |
| `rune-media-av` 格式覆盖不足（MF 依赖系统解码器）且 Windows 非 1× 速率无音频时间伸缩 | 会造成格式/倍速功能回退 | 已决定不采用其作为主播放器，继续 libmpv；播放后端接口保持抽象，后续可重新评估 |
| GPLv2+ 合规缺失：未随发布物提供完整对应源码、构建说明或第三方许可声明 | 许可证违约/下架风险 | Phase 0 建好许可证材料骨架与构建脚本；CI/发布检查单校验 `licenses/`、`THIRD_PARTY_NOTICES.md`、源码包与二进制版本一一对应；关于页固定署名与源码地址 |
| Rune 缺少成熟控件（虚拟化图片网格、复杂多选列表、树定位滚动） | 开发量增加、交互回归 | 用 `virtual_rows`/`virtual_items` 自建网格并封装组件；以 `docs/ARCHITECTURE.md` 为行为规格；headless 测试覆盖选择/滚动/键盘 |
| 中文输入法（IME）与文本输入细节问题 | 搜索、重命名、备注不可用 | Phase 0 用真实中文输入法验证候选框定位、组合态、Enter/Esc 行为；不满足时提 issue/自建编辑控件兜底 |
| 窗口/弹窗尺寸、DPR、多显示器缩放还原差异 | 弹窗跑到屏幕外 | 沿用 `WindowSizeRules` 夹取逻辑；Windows 物理像素与 Rune 逻辑点换算写测试；Spike 覆盖 100%/150%/200% 缩放 |
| Rune 视图重建性能（大列表、动图、播放进度） | 卡顿、CPU 偏高 | 严格区分 `Tracked`/`region`/`memo` 与 `Live<T>`；列表虚拟化；`poll` 返回准确；基准测试纳入 Phase 4/5 |
| 拖放时序无法复刻「Drop 先返回再置顶打开导入窗口」 | 拖放体验回归、窗口被压后面 | Rune `El::on_drop_files` + 下一轮更新窗口层级；退路：`windows` crate 自建 `IDropTarget` 挂到窗口 HWND |
| MediaInfo / libmpv 原生 DLL 加载与分发问题 | 元数据或播放失效 | 启动时校验并给出明确错误；构建脚本把固定版本 DLL 一并复制到 `dist/FrameShelf/` 并校验加载；干净机测试 |
| 交互细节多（ARCHITECTURE 记录大量历史修复） | 验收反复 | 将历史修复点转成 Phase 4 回归清单；每项修复对应 headless 测试或人工检查 |
| 迁移期间 WPF 版本仍在修 bug | 双线分叉 | 迁移期新功能冻结，仅修关键 bug 并同步到 Rust 分支；按周记录 parity 状态 |
| 测试迁移低估（ViewModel 测试依赖 WPF Dispatcher） | 测试数量下降、信心不足 | 先把 ViewModel 状态机与规则下沉到 `frameshelf-ui`/`frameshelf-core` 纯逻辑层；用 Rune headless `Runtime` 驱动交互断言；剩余以组件测试 + 清单覆盖 |
| 后续 Android / 局域网需求设计过晚导致返工 | 数据层/UI 与远程访问耦合，重写成本增加 | 本期只做三件事：core 数据源 trait 抽象、模型可序列化、UI 响应式布局意识；平台代码全部隔离在平台 crate；Phase 6 前做一次协议与同步边界评审 |
| 便携构建目录更新时丢失用户数据或原生 DLL 未同步 | 更新后无法启动或配置丢失 | 用户数据固定存 `%LOCALAPPDATA%` 与资源库内 `.frameshelf`，与 `dist/` 解耦；构建脚本原子替换输出目录并一并复制匹配版本的原生 DLL/许可文件；发布校验版本号与 DLL 版本一致 |
| 第三方预编译 libmpv 的依赖未固定、合规边界变宽 | 产物与源码不能逐字节对应；组合作品许可变为 GPLv3 | `third_party/versions.lock` 固定归档与包内文件 SHA-256、记录 mpv/FFmpeg commit 与构建参数；`third_party/libmpv-dependencies.md` 列出静态依赖与未固定项；发布前由维护者确认 GPLv3 与源码提供方式是否可接受，否则回到固定依赖版本的自建构建或更换提供方（2026-12-20 已确认接受按 GPLv3 分发并接受未固定静态依赖来源的残余风险） |

---

## 6. 测试与质量策略

- **Rust 单元测试**：规则、指纹、缓存、设置、解析等纯逻辑 1:1 迁移；依赖 Windows API 的测试在 Windows 上运行。
- **集成测试**：`tempfile` 创建资源库，覆盖 SQLite schema/迁移、导入、整理、查重、缩略图缓存、时长索引。
- **兼容性测试**：`tests/fixtures/legacy-library`（旧版生成）+ 新版打开读取断言；`legacy-settings.json` 读取断言。
- **Rune headless UI 测试**：用 `rune::Runtime` / `App::headless_runtime` 在 `cargo test` 中驱动点击、键盘、文本输入（含快捷键路由），断言元素树（key/role/label/选中/勾选状态）与关键布局；必要时用 `--snap` / `--tree` 生成快照与结构 dump 做回归。纯视觉样式用少量快照人工评审。
- **原生人工回归**：资源管理器拖放与置顶时序、文件/文件夹对话框、libmpv 实际画面与设备音频、DPI/多显示器、干净环境运行 `dist/FrameShelf/` 构建产物、更新源码后重新构建升级。
- **许可证合规检查**：发布前校验脚本校验 `LICENSE`（GPLv2+）、`licenses/`、`THIRD_PARTY_NOTICES.md`、mpv/FFmpeg 源码包与构建说明齐全且版本与随包 DLL 一致；检查关于页署名与源码获取链接。
- **CI**：`rune check`（pin 对齐）、`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`、headless UI 测试；Windows runner 覆盖 MSVC 构建与打包。
- **性能基准**：脚本生成 10k 媒体记录库，测量打开、筛选、滚动加载、查重耗时与内存，与 WPF 版本对比存档；同时测 `CpuFirst::Maybe` 无独显/WARP 环境的可用性。

---

## 7. 已确认事项与待确认项

已确认：

- 开源协议调整为 **GPLv2+（GPL-2.0-or-later）**，`LICENSE` 已更新。
- UI 采用 **Rune**，接受预发布形态，**基于固定 revision 开发**（不随意升级）。
- 视频播放采用 **libmpv**（第三方预编译 GPL 构建，经 `El::native_view` 嵌入），不采用 `rune-media-av::Player`。
- **平台路线**：当前先交付 Windows 功能等价；后续计划开发 **Android 版本**，并支持通过**局域网访问另一台设备上的资源**（本期仅做架构预留，见 2.5）。
- **打包与更新方式**：以「下载源码 → 执行构建脚本 → 运行构建产物（便携 `dist/FrameShelf/`）」为主要方式，更新即拉取新源码/tag 重新构建；不做强制安装器，MSIX/安装器留作可选。
- **数据兼容方向（单向、最简单兼容）**：只保证尝试读取旧版创建的资源库、`settings.json` 与缩略图缓存；读取失败时提示并丢弃旧数据（旧 `.frameshelf` 改名 `.frameshelf.discarded`，旧设置改名 `settings.json.bad`），然后基于新版创建/初始化数据。不要求旧版 WPF 能打开新版数据。
- **依赖获取与构建**：可直接访问 GitHub，Rune 按固定 revision 拉取（Phase 0 选定具体 revision 后写入 `.rune-pin.json`）；libmpv / FFmpeg 使用**第三方预编译版本**（`shinchiro/mpv-winbuild-cmake` 发布的 `mpv-dev-x86_64` 包），由 `third_party/versions.lock` 固定归档与包内文件 SHA-256、`scripts/fetch-libmpv.ps1` 下载并校验，源码由 `scripts/package-sources.ps1` 归档；本项目不再自行编译 mpv / FFmpeg。
- **预编译 libmpv 的许可与合规边界（2026-12-20 已确认）**：接受随预编译 `libmpv-2.dll` 按 GPLv3 组合作品条款分发；接受不逐项固定/归档未固定版本静态依赖源码的现状，保留上游仓库地址与构建日期说明，残余风险由维护者确认接受（见 `THIRD_PARTY_NOTICES.md`）。

进入 Phase 0 前待确认：

1. 现有 WPF 代码与迁移期策略：迁移期间是否冻结新功能、只修关键 bug；完成后 WPF 代码归档到分支还是保留在原目录（建议打 tag `v0.1-wpf` 后归档到 `legacy/wpf` 分支）。
2. 正式替换的判定标准（建议：连续 2 周日常使用无阻断问题 + 验收清单无 P0/P1 遗留 + 性能对比不回退超过 20%）。
3. 后续 Android / 局域网的范围细节（可延后到 Phase 6 前确认）：远程访问先做到只读浏览/播放还是直接支持标签/评分/标记写入；是否需要多用户/多设备并发；发现方式（mDNS 自动发现是否必须）；是否要求加密传输（TLS/配对码+token）与端口/防火墙策略。
