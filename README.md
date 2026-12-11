# FrameShelf

FrameShelf 是一个面向本地媒体收藏的 Windows 桌面浏览器。指定一个文件夹，即可批量浏览其中的图片与视频，在侧边栏查看大图或播放视频，读取分辨率、时长等详细信息，并通过评分、标签进行整理与筛选。

> **当前状态：项目脚手架。** 解决方案、目录结构、依赖接入、文件夹扫描与列表展示已完成；缩略图、预览/播放、MediaInfo 元数据、SQLite 评分/标签尚未实现。

## 功能规划

- [x] 选择文件夹并列出其中的图片与视频（当前为非递归）
- [x] MVVM 基础框架与依赖接入
- [ ] 缩略图网格：Windows Shell 优先，ffmpeg 兜底，本地缓存
- [ ] 侧边栏大图预览（SkiaSharp）与视频播放（LibVLCSharp）
- [ ] 详细信息：文件大小、分辨率、视频时长、编码、码率等（MediaInfo）
- [ ] 视频评分（0–5 星）与按评分筛选
- [ ] 标签管理、按标签筛选
- [ ] 双击使用 Windows 默认程序打开
- [ ] 大目录性能优化（虚拟化、异步缩略图队列、取消与缓存）
- [ ] 搜索与排序

## 技术栈

| 领域 | 选型 | 版本 |
| --- | --- | --- |
| UI 框架 | WPF / .NET 10 | SDK 10.0.103 |
| MVVM | CommunityToolkit.Mvvm | 8.4.2 |
| 视频播放 | LibVLCSharp.WPF + VideoLAN.LibVLC.Windows | 3.10.2 / 3.0.24 |
| 元数据 | MediaInfo.Wrapper.Core（含 MediaInfo.Core.Native） | 26.10.0 |
| 图片解码 | SkiaSharp + SkiaSharp.Views.WPF | 4.159.0 |
| 本地存储 | Microsoft.Data.Sqlite | 10.0.16 |
| 缩略图 | Windows Shell（优先）+ ffmpeg（兜底）+ 本地缓存 | 规划中 |

依赖版本统一由 [`Directory.Packages.props`](Directory.Packages.props) 管理（Central Package Management）。

## 环境要求

- Windows 10 2004（build 19041）或更高版本 / Windows 11，x64
- [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0) 10.0.103 或兼容版本
- Git
- **ffmpeg / ffprobe**：仅在缩略图兜底与部分探测场景需要，需加入 `PATH`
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

当前版本启动后：

1. 点击右上角「选择文件夹…」；
2. 选择包含图片/视频的文件夹；
3. 左侧列表会显示扫描结果，右侧显示文件基础信息。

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
│     ├─ Helpers/                 # 工具方法
│     ├─ Models/                  # 领域模型（MediaItem、MediaKind...）
│     ├─ Services/                # 扫描、缩略图、元数据、播放、存储
│     ├─ Themes/                  # 颜色、样式、控件模板
│     ├─ ViewModels/              # MVVM ViewModel
│     ├─ Views/                   # 窗口与页面
│     └─ AppServices.cs           # 组合根（后续接入 DI）
└─ tests/                         # 测试项目（待添加）
```

各层职责与数据流见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。

## 数据存储

评分与标签计划存储在：

```text
%LOCALAPPDATA%\FrameShelf\library.db
```

数据库以文件路径作为媒体主键，包含 `media`、`tags`、`media_tags` 三张表。详细 schema 见架构文档。

## 开发约定

- 采用 MVVM：View 只负责布局与交互，状态放在 ViewModel，IO/系统能力封装在 Service。
- 文件枚举、元数据读取、缩略图生成均使用异步与取消令牌，避免阻塞 UI 线程。
- 依赖通过接口注入；当前使用轻量组合根 `AppServices`，后续可替换为 `Microsoft.Extensions.DependencyInjection`。
- 目标框架为 `net10.0-windows10.0.19041.0`：这是 SkiaSharp.Views.WPF 4.x 的最低 Windows 版本要求。
- 每个新功能尽量附带对应测试；测试项目尚未创建。

## 文档

- [架构设计](docs/ARCHITECTURE.md)
- [开发环境报告](docs/ENVIRONMENT.md)
- [迭代路线图](docs/ROADMAP.md)

## 许可

尚未选择开源许可证。发布前请补充 `LICENSE`。
