# FrameShelf

FrameShelf 是一个面向本地媒体收藏的 Windows 桌面管理器：在指定文件夹下创建资源库，把图片与视频导入其中，即可按文件夹、标签、评分浏览与整理，在右侧预览大图或播放视频，并查看分辨率、时长等详细信息。

> **当前状态：** 项目采用 Rust + Rune + libmpv 实现；原 C# / WPF 版本仅保留在存档分支 `archive/wpf`，`main` 不再包含 C# 代码。

## 仓库结构

```text
FrameShelf/
├─ Cargo.toml                     # Rust workspace
├─ crates/
│  ├─ frameshelf-core/            # 领域模型、纯规则、SQLite 存储、业务服务（无 UI / 平台依赖）
│  ├─ frameshelf-version/         # 三段式版本号（零依赖，core / update 共用）
│  ├─ frameshelf-media/           # libmpv（播放与截帧）、MediaInfo、skia 图片/动图
│  ├─ frameshelf-platform-win/    # Windows Shell / 回收站 / 自然排序 / 窗口辅助
│  ├─ frameshelf-update/          # 应用内更新：清单签名校验、WinHTTP 下载、解压校验、更新助手
│  ├─ frameshelf-release-signer/  # 发布用 Ed25519 密钥与清单签名工具
│  ├─ frameshelf-ui/              # Rune 界面层：AppState、主题、组件、视图、弹窗、快捷键
│  ├─ frameshelf-app/             # 可执行入口与组合根
│  └─ frameshelf-test-support/    # 测试支撑：统一解析 tests/fixtures 夹具路径（dev 依赖）
├─ tests/
│  └─ fixtures/                   # 旧版资源库兼容性夹具（settings.json 夹具在 frameshelf-core 内）
├─ scripts/                       # 构建、运行、预编译 libmpv 获取与发布校验脚本
├─ third_party/                   # 第三方预编译 libmpv 的版本锁定与依赖清单
├─ licenses/                      # 随包分发的第三方许可证文本
└─ docs/                          # 架构与数据格式等技术文档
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

- [架构说明](docs/ARCHITECTURE.md)
- [数据格式与兼容性契约](docs/DATA_COMPATIBILITY.md)
- [更新系统说明](docs/UPDATES.md)
- [第三方依赖与许可声明](THIRD_PARTY_NOTICES.md)

## 许可

本项目采用 **GNU General Public License v2.0 或更高版本（GPL-2.0-or-later，GPLv2+）**，见 [LICENSE](LICENSE)。
