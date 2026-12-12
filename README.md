# FrameShelf

FrameShelf 是一个面向本地媒体收藏的 Windows 桌面管理器。在指定文件夹下创建资源库，把图片与视频导入其中，即可按文件夹、标签、评分浏览与整理，在右侧预览大图或播放视频，并查看分辨率、时长等详细信息。

> **当前状态：首个可用版本。** 资源库、导入（复制 / 引用）、文件夹整理、重命名、三栏界面、缩略图、预览与播放、MediaInfo 元数据、视频进度标记、评分与标签（含分组）与筛选均已实现，并通过 403 个单元测试验证。设置页、文件夹变化监视、日志与安装包尚未实现。

## 功能

- [x] 资源库：在指定文件夹下创建与打开，数据（SQLite、元数据、缩略图）随库存放并默认隐藏
- [x] 启动时自动打开最近访问的资源库
- [x] 导入媒体：复制、剪切到资源库或仅引用原文件，只有导入过的媒体才能查看
- [x] 拖放导入：把文件或文件夹从资源管理器拖到中间的浏览区，松开后弹出导入窗口，拖入的内容已经加进来源列表，再自行选择复制 / 剪切 / 仅引用；拖入的文件与「添加文件…」一致（作为单个文件），拖入的文件夹与「添加文件夹…」一致（保留子目录结构），默认目标文件夹为文件夹树中选中的文件夹（拖动时高亮提示）
- [x] 文件夹整理：文件夹树支持多层级，按名称自然排序（数字按数值比较，与资源管理器一致）、默认折叠，点击文件夹只显示该文件夹的媒体（不含子文件夹）；可手动新建、重命名（F2 或右键菜单）子文件夹，并把库内文件移动到其他文件夹（「移动到…」或 Ctrl+M，目标文件夹选择框中的文件夹树同样按名称自然排序、默认折叠；打开时自动选中并滚动到文件原来所在的文件夹，即使当前在看「全部媒体」或搜索结果）
- [x] 顶层文件夹手动排序：右键菜单的「置顶」把选中的顶层文件夹排到最上面，其余文件夹顺序不变；文件夹面板的「排序」可在「按名称排序」和「手动排序」之间切换，手动顺序保存在资源库中，切到名称排序再切回来仍是原来的顺序；子文件夹始终按名称排序，正在按名称排序时置顶会自动切到手动顺序
- [x] 重命名：选中库内文件后按 F2 或点击「重命名…」，在保持扩展名不变的前提下修改文件名；在文件夹树中选中文件夹后按 F2 或使用右键菜单可重命名文件夹，磁盘目录与其下所有媒体的记录同步更新；外部引用不参与重命名
- [x] 三栏界面：文件夹树与标签管理 / 资源浏览 / 预览与详情，各区域大小可拖动调整并记忆
- [x] 缩略图网格：Windows Shell 优先，ffmpeg 兜底（视频），SkiaSharp 兜底（图片），缓存在资源库内；每个资源库的缓存默认上限 1 GB，超出后按最久未访问的顺序删除
- [x] 资源浏览缩放：每行 10 个到 2 个文件（滑块或 Ctrl + 滚轮）
- [x] 右侧图片大图预览（缩放、平移）与视频播放（LibVLCSharp）；GIF 等动图选中后自动逐帧播放，可暂停 / 继续
- [x] 视频倍速播放：预览标题栏的「倍速」下拉框提供 0.5×、0.75×、1×、1.25×、1.5×、2×，播放中切换立即生效，换视频不用重新设置；上次选的速度记在应用配置里，下次启动沿用；播放时也可用 [ / ] 减速 / 加速
- [x] 视频进度标记：按当前播放进度添加标记并填写备注（一个视频可添加多个），标记点显示在进度条上，点击标记点或标记块即可跳转到对应进度，也可编辑备注、删除标记
- [x] 详细信息：文件大小、分辨率、视频时长、编码、码率、帧率（MediaInfo）
- [x] 视频评分（0–5 星）与标签：标签先在标签管理中创建，再通过「+ 添加标签」的选择框分配给文件，已有标签以可移除的标签块显示，一个文件可有多个标签
- [x] 标签分组：标签可在左下「标签管理」中归入分组（一个标签最多属于一个分组，未归组的显示在“未分组”下），分组可新建、重命名、删除（删除分组只把其中的标签变为未分组），也可以把已有标签移到其他分组；分组只用于整理和查找标签，不影响筛选与媒体上的标签
- [x] 分组同时用于「添加标签」的选择框：按分组折叠浏览，搜索标签名或分组名都能找到对应的标签
- [x] 按文件夹、评分、标签、文件名筛选与排序；排序字段包含文件名、大小、时长、修改时间、评分、导入时间与随机，非视频文件按 0 时长参与排序
- [x] 随机排序：在排序方式中选择「随机」，或点击工具栏的「随机」按钮把当前筛选结果打乱；每点一次换一种顺序，点击其它筛选或刷新列表不会改变已打乱的结果
- [x] 视频时长后台索引：只在「时长」排序下读取当前选中文件夹里的视频；切到「时长」排序时先按已有数据排序，同时补齐该文件夹中还没有时长的视频，状态栏显示读取进度条，该文件夹的视频全部读取完成后按完整时长再排序一次（保留选中项，滚动位置停在原来位于顶部的条目上）；其它排序方式、以及「全部媒体」这类汇总视图都不读取任何文件
- [x] 机械硬盘友好的读取调度：数据库读写、缩略图缓存命中检查、丢失文件检查与文件夹树遍历都离开 UI 线程，数据库操作串行执行，排序与筛选不再卡住界面
- [x] 移出资源库（库内文件进入回收站）、丢失文件标记、双击使用默认程序打开；文件或文件夹被手动移走后，丢失的条目仍可正常移出资源库或删除文件夹
- [x] 长任务进度条：状态栏用同一条进度条显示当前的长任务——批量移动（「正在移动 3/12」）、移出到回收站（「正在移出 3/12」）、删除文件夹、打开 / 刷新资源库（读取文件夹与检查丢失文件）以及后台读取视频时长；有明确总数时按文件推进，整目录回收与文件夹遍历这类无法逐个推进的步骤显示来回移动的不确定进度，正在执行的命令优先于后台的时长读取
- [ ] 大资源库性能优化（分页加载）
- [ ] 设置页、文件夹变化监视、日志与安装包

## 技术栈

| 领域 | 选型 | 版本 |
| --- | --- | --- |
| UI 框架 | WPF / .NET 10 | SDK 10.0.103 |
| MVVM | CommunityToolkit.Mvvm | 8.4.2 |
| 视频播放 | LibVLCSharp.WPF + VideoLAN.LibVLC.Windows | 3.10.2 / 3.0.24 |
| 元数据 | MediaInfo.Wrapper.Core（含 MediaInfo.Core.Native） | 26.10.0 |
| 图片解码 | SkiaSharp + SkiaSharp.Views.WPF | 4.159.0 |
| 本地存储 | Microsoft.Data.Sqlite（每个资源库一个 `library.db`） | 10.0.16 |
| 缩略图 | Windows Shell（优先）+ ffmpeg（视频兜底）+ SkiaSharp（图片兜底）+ 资源库内缓存 | 已实现 |

依赖版本统一由 [`Directory.Packages.props`](Directory.Packages.props) 管理（Central Package Management）。

## 环境要求

- Windows 10 2004（build 19041）或更高版本 / Windows 11，x64
- [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0) 10.0.103 或兼容版本
- Git
- **ffmpeg / ffprobe**：仅在缩略图兜底与部分探测场景需要，需加入 `PATH`（或之后在设置页中指定）
- **MediaInfo CLI**：可选，仅用于开发期验证；应用运行时使用 NuGet 内置的 MediaInfo 原生库
- 无需单独安装 VLC，`VideoLAN.LibVLC.Windows` 会随构建输出复制 libVLC

环境检测详情与安装命令见 [`docs/ENVIRONMENT.md`](docs/ENVIRONMENT.md)。

## 快速开始

```powershell
git clone <repo-url> FrameShelf
cd FrameShelf

dotnet restore
dotnet build
dotnet run --project src/FrameShelf.App
```

也可以直接用 Visual Studio 或 JetBrains Rider 打开 `FrameShelf.sln`。

启动后：

1. 点击「新建…」选择文件夹创建资源库，或用「打开…」打开已有资源库；也可以用 `FrameShelf.exe --library <路径>` 直接打开；
2. 点击「导入…」选择文件或文件夹，选择「复制到资源库」或「仅登记外部引用」；也可以直接把文件或文件夹从资源管理器拖到中间的浏览区，导入窗口会带着这些来源打开，目标文件夹默认为当前选中的文件夹；
3. 在左侧文件夹树中筛选，在中间浏览（Ctrl + 滚轮缩放），在右侧预览、查看元数据、评分与标签；想随便翻翻时点工具栏的「随机」，每点一次顺序都会变。

方向键移动选择（视频开始播放后改为 → 快进 5 秒、← 快退 5 秒，↑ / ↓ 调节音量，[ / ] 减速 / 加速），Enter 或双击用系统默认程序打开，F2 重命名（文件夹树中重命名文件夹），Delete 移出资源库。

视频下方是进度标记条：播放或拖动进度条到需要的位置后点击「＋ 添加标记」，输入备注（可留空）即可记录当前进度；进度条上的圆点和下方的标记块都可以点击跳转，标记块右侧的 ✎ / × 用于编辑备注和删除标记。一个视频可以添加任意多个标记，标记保存在资源库中。

## 构建发布版本

```powershell
dotnet publish src/FrameShelf.App -c Release -r win-x64 --self-contained false -o publish
```

产物在 `publish/`（约 170 MB，已被 `.gitignore` 忽略），入口是 `publish\FrameShelf.exe`，目标机器需要安装 .NET 10 桌面运行时。发布时会自动去掉用不到的 libVLC 架构（x86、ARM64）和 SkiaSharp 的原生符号文件。

如果希望目标机器不安装 .NET 也能运行，可以发布自包含版本：

```powershell
dotnet publish src/FrameShelf.App -c Release -r win-x64 --self-contained true -o publish-sc
```

只做编译的话用 `dotnet build FrameShelf.sln -c Release`，产物在 `src/FrameShelf.App/bin/Release/`。

## 目录结构

```text
FrameShelf/
├─ FrameShelf.sln
├─ Directory.Build.props          # 通用编译属性
├─ Directory.Packages.props       # 集中管理 NuGet 版本
├─ global.json                    # 固定 .NET SDK 版本
├─ docs/
│  ├─ ARCHITECTURE.md             # 架构与关键流程设计
│  ├─ ENVIRONMENT.md              # 开发环境检测报告
│  └─ ROADMAP.md                  # 迭代路线图
├─ src/
│  └─ FrameShelf.App/
│     ├─ Assets/                  # 图标等资源
│     ├─ Controls/                # 自定义控件
│     ├─ Converters/              # XAML 值转换器
│     ├─ Helpers/                 # 缩略图加载、图片解码等工具
│     ├─ Models/                  # 领域模型（MediaRecord、Library、MediaQuery...）
│     ├─ Services/                # 资源库、导入、存储、缩略图、元数据、对话框
│     ├─ Themes/                  # 颜色、样式、控件模板
│     ├─ ViewModels/              # MVVM ViewModel
│     ├─ Views/                   # 窗口、面板与对话框
│     └─ AppServices.cs           # 组合根
└─ tests/
   └─ FrameShelf.App.Tests/       # xUnit 单元测试
```

各层职责与数据流见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。

## 数据存储

资源库的数据全部存放在资源库文件夹内的隐藏目录 `.frameshelf` 中：

```text
<资源库文件夹>/
├─ .frameshelf/        # 隐藏：library.json、library.db、thumbnails/
└─ ...                 # 复制导入的媒体文件
```

数据库包含 `media`、`media_metadata`、`tags`、`tag_groups`、`media_tags`、`media_markers`、`folder_order` 等表：库内文件记录相对路径，外部引用记录绝对路径，标签属于可选的一个分组（`tags.group_id`），视频的进度标记与备注存在 `media_markers` 中，随媒体记录一起删除；顶层文件夹的手动顺序存在 `folder_order` 中，文件夹树当前使用的排序方式存在 `library_info` 的 `folder_sort_mode` 里（两者都随资源库迁移）。详细 schema 见架构文档。

应用级配置（窗口与分栏布局、缩放级别、视频播放速度、最近打开的资源库、ffmpeg 路径、缩略图缓存上限）存放在 `%LOCALAPPDATA%\FrameShelf\settings.json`，不写入资源库。缩略图缓存上限对应 `thumbnailCacheLimitBytes`，默认 1 GB（按每个资源库计算），设为 `0` 表示不限制。

## 开发约定

- 采用 MVVM：View 只负责布局与交互，状态放在 ViewModel，IO/系统能力封装在 Service。
- 文件枚举、元数据读取、缩略图生成均使用异步与取消令牌，避免阻塞 UI 线程。
- 数据库访问一律走 `SqliteLibraryStore`，由它把操作串行投递到工作线程：`Microsoft.Data.Sqlite` 的异步接口实际上是同步的，直接在 UI 线程上 `await` 查询会让整次读取（含磁盘）占用 UI 线程，机械硬盘上表现为排序、筛选时卡死。新增涉及磁盘的代码同样要离开 UI 线程。
- 资源库数据统一放在隐藏目录 `.frameshelf`；浏览与筛选基于数据库，不依赖实时扫描磁盘。
- 依赖通过接口注入，由 `AppServices` 组合；视图模型不直接引用窗口类型，窗口与对话框通过 `IDialogService` 打开。
- 目标框架为 `net10.0-windows10.0.19041.0`：这是 SkiaSharp.Views.WPF 4.x 的最低 Windows 版本要求。
- 测试项目为 `tests/FrameShelf.App.Tests`（xUnit），运行 `dotnet test FrameShelf.sln`；每个新功能尽量附带对应测试。

## 文档

- [架构设计](docs/ARCHITECTURE.md)
- [开发环境报告](docs/ENVIRONMENT.md)
- [迭代路线图](docs/ROADMAP.md)

## 许可

本项目采用 [MIT 许可证](LICENSE)。
