# FrameShelf

FrameShelf 是一个面向本地媒体收藏的 Windows 桌面管理器：在指定文件夹下创建资源库，把图片与视频导入其中，即可按文件夹、标签、评分浏览与整理，在右侧预览大图或播放视频，并查看分辨率、时长等详细信息。

> **当前状态：Rust 重写版本已合入 `main`。** 仓库使用 Rust + Rune + libmpv 实现；原 C# / WPF 版本仅保留在存档分支 `archive/wpf`，`main` 不再包含 C# 代码。功能清单、兼容性要求与重写记录见 [`docs/RUST_REWRITE_PLAN.md`](docs/RUST_REWRITE_PLAN.md)、[`docs/REWRITE_CHECKLIST.md`](docs/REWRITE_CHECKLIST.md)。

## 仓库结构

```text
FrameShelf/
├─ Cargo.toml                     # Rust workspace
├─ crates/
│  ├─ frameshelf-core/            # 领域模型、纯规则、SQLite 存储、业务服务（无 UI / 平台依赖）
│  ├─ frameshelf-media/           # libmpv（播放与截帧）、MediaInfo、skia 图片/动图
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
└─ spikes/                        # 重写前技术验证
```

依赖方向：`frameshelf-app` 负责组合；`frameshelf-ui`、`frameshelf-media`、`frameshelf-platform-win` 依赖 `frameshelf-core` 的模型与 trait 抽象；`frameshelf-core` 不依赖 Rune 或 Windows API。

原 C# / WPF 版本归档在独立分支 `archive/wpf`（完整源码位于该分支根目录）。

## 快速开始

```powershell
cargo check
cargo test

# 构建便携目录 dist/FrameShelf/ 并运行
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run.ps1
```

## 文档

- [Rust 重写计划](docs/RUST_REWRITE_PLAN.md)
- [重写验收清单](docs/REWRITE_CHECKLIST.md)
- [架构设计（WPF 基线）](docs/ARCHITECTURE.md)
- [开发环境报告](docs/ENVIRONMENT.md)
- [迭代路线图](docs/ROADMAP.md)

## 许可

本项目采用 **GNU General Public License v2.0 或更高版本（GPL-2.0-or-later，GPLv2+）**，见 [LICENSE](LICENSE)。
