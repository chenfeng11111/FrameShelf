# FrameShelf

FrameShelf 是一个面向本地媒体收藏的 Windows 桌面管理器：在指定文件夹下创建资源库，把图片与视频导入其中，即可按文件夹、标签、评分浏览与整理，在右侧预览大图或播放视频，并查看分辨率、时长等详细信息。

> **当前状态：Rust 重写启动阶段。** 仓库根目录正在搭建 Rust + Rune + libmpv 的新实现；原有 C# / WPF 实现已归档到 [`legacy/wpf/`](legacy/wpf/README.md) 作为行为参照与回归基线。功能清单、兼容性要求与分阶段计划见 [`docs/RUST_REWRITE_PLAN.md`](docs/RUST_REWRITE_PLAN.md)。

## 仓库结构

```text
FrameShelf/
├─ Cargo.toml                     # Rust workspace
├─ crates/
│  ├─ frameshelf-core/            # 领域模型、纯规则、SQLite 存储、业务服务（无 UI / 平台依赖）
│  ├─ frameshelf-media/           # libmpv、MediaInfo、skia 图片/动图、ffmpeg
│  ├─ frameshelf-platform-win/    # Windows Shell / 回收站 / 自然排序 / 窗口辅助
│  ├─ frameshelf-ui/              # Rune 界面层：AppState、主题、组件、视图、弹窗、快捷键
│  └─ frameshelf-app/             # 可执行入口与组合根
├─ tests/
│  ├─ fixtures/                   # 旧版资源库与 settings.json 兼容性夹具
│  └─ ui/                         # Rune headless 界面测试
├─ scripts/                       # 构建、运行、预编译 libmpv 获取与源码归档脚本
├─ third_party/                   # 第三方预编译 libmpv 的版本锁定与依赖清单
├─ licenses/                      # 随包分发的第三方许可证文本
├─ docs/                          # 架构、环境、路线图与 Rust 重写计划
└─ legacy/wpf/                    # 归档的 C# / WPF 参考实现
```

依赖方向：`frameshelf-app` 负责组合；`frameshelf-ui`、`frameshelf-media`、`frameshelf-platform-win` 依赖 `frameshelf-core` 的模型与 trait 抽象；`frameshelf-core` 不依赖 Rune 或 Windows API。

归档基线对应 Git tag `v0.1-wpf`。

## 快速开始

Rust 脚手架（尚未接入 Rune 界面）：

```powershell
cargo check
cargo test
```

归档的 WPF 版本：

```powershell
cd legacy/wpf
dotnet test FrameShelf.sln
```

WPF 版本的完整说明、构建发布与功能清单见 [`legacy/wpf/README.md`](legacy/wpf/README.md)。

## 文档

- [Rust 重写计划](docs/RUST_REWRITE_PLAN.md)
- [架构设计（WPF 基线）](docs/ARCHITECTURE.md)
- [开发环境报告](docs/ENVIRONMENT.md)
- [迭代路线图](docs/ROADMAP.md)

## 许可

本项目采用 **GNU General Public License v2.0 或更高版本（GPL-2.0-or-later，GPLv2+）**，见 [LICENSE](LICENSE)。
