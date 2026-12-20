# 第三方预编译 libmpv

FrameShelf **不自行编译 mpv / FFmpeg**，固定使用第三方发布的预编译 libmpv 包。本文说明来源、获取方式、许可证影响与升级步骤。

## 当前固定版本

| 项目 | 内容 |
| --- | --- |
| 提供方 | `shinchiro/mpv-winbuild-cmake`（CMake + MinGW-w64 交叉构建；其 README 指向的下载站为 SourceForge `mpv-player-windows`） |
| 发布 | release `20261210`，资产 `mpv-dev-x86_64-20261210-git-afd386480c.7z` |
| 归档 SHA-256 | `9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5` |
| `libmpv-2.dll` SHA-256 | `0cdea144d82472c0fa7b74e6184d30cbea123d2bcad9f4f8dec9bded4fccb62a` |
| mpv | `v0.42.0-269-gafd386480`，commit `afd386480c27e8556e9fdef503a9ca82ab754d4f` |
| FFmpeg | `N-129782-ga08586ab6`，commit `a08586ab61540afbf523538f6896af8969a22483` |
| 构建脚本 | `mpv-winbuild-cmake` tag `20261210`，commit `75033c1e5b207aee88d0c44a5839331ba64dfb5d` |

完整记录（包内各文件的大小与哈希、mpv / FFmpeg 的构建参数、源码归档哈希）见 `versions.lock`。

包内只有一个需要分发的原生库 `libmpv-2.dll`：FFmpeg 与其他依赖都静态链接在里面，不附带其他 DLL。`include/mpv/*.h` 供 FFI 绑定对照签名，`libmpv.dll.a` 是 MinGW 导入库，本项目用 `libloading` 动态加载，不使用它。

## 获取与校验

```powershell
# 下载、校验并暂存到 target/libmpv/（target/ 已被 .gitignore 忽略）
powershell -ExecutionPolicy Bypass -File scripts\fetch-libmpv.ps1

# github.com 不可直连时指定镜像前缀
powershell -ExecutionPolicy Bypass -File scripts\fetch-libmpv.ps1 -Mirror https://gh-proxy.com/

# 下载慢时走代理（curl.exe 不会自动读取 Windows 系统代理）
powershell -ExecutionPolicy Bypass -File scripts\fetch-libmpv.ps1 -Proxy http://127.0.0.1:7897
# 也可以设置环境变量 FRAMESHELF_PROXY 或 HTTPS_PROXY

# 只校验已暂存的文件
powershell -ExecutionPolicy Bypass -File scripts\fetch-libmpv.ps1 -VerifyOnly

# 随后组装便携目录（会把 target/libmpv/ 下的 DLL 复制到 dist/FrameShelf/）
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

脚本行为：先比对缓存归档的 SHA-256，不一致就重新下载（可断点续传）；解压后逐个校验 `versions.lock` 里列出的包内文件；全部通过才写入 `target/libmpv/` 并生成 `SHA256SUMS.txt`。任何一步不一致都会失败退出，不会使用未校验的文件。

## 许可证影响

- mpv 自身是 GPL-2.0-or-later（该构建没有关闭 mpv 默认的 `gpl` 选项）。
- 包内 FFmpeg 以 `--enable-gpl --enable-version3` 构建（未启用 `--enable-nonfree`），即 GPL-3.0-or-later。
- 因此 `libmpv-2.dll` 本身以及随它分发的 FrameShelf 组合作品按 **GPLv3** 条款分发。FrameShelf 自身声明为 GPL-2.0-or-later，允许按 GPLv3 分发；随包需要同时提供 GPLv3 全文（`licenses/ffmpeg/COPYING.GPLv3`）。
- 提供方没有固定全部静态依赖的 commit：`libmpv-dependencies.md` 列出了 `libmpv-2.dll` 静态链接的依赖、源码地址与固定情况，其中 46 项只取构建当时的上游默认分支。这些依赖的对应源码只能以上游在构建日期（2026-12-09/10）前后的版本为准。
- 各静态依赖的许可证已逐项补录并归档于 `licenses/libmpv-static/`（87 项组件、102 个文件，含 `manifest.json` 记录来源 URL/ref 与 SHA-256）；未固定版本的许可证文本按默认分支 HEAD 抓取，限制见上。
- `scripts/package-sources.ps1` 归档 mpv、FFmpeg 与构建脚本的源码到 `dist/sources/`（重复执行会复用已校验归档并原子替换）；`scripts/build.ps1` 每次构建前刷新该源码包并复制到便携目录的 `sources/`。静态依赖的源码需要按 `libmpv-dependencies.md` 另行提供或以书面要约方式给出。
- 维护者确认记录（2026-12-20）：已认可按 GPLv3 组合作品条款分发；接受不逐项固定/归档未固定静态依赖源码的现状，保留上游仓库地址与构建日期说明，残余风险由维护者确认接受。

## 升级步骤

1. 在提供方的 Releases 中选定新的 `mpv-dev-x86_64-*.7z`，记录资产 URL 与 digest（GitHub Releases API 的 `digest` 字段）。
2. 下载并解压，记录 `libmpv-2.dll` 等包内文件的 SHA-256；从资产名与 DLL 自报版本解析 mpv / FFmpeg commit（短 sha 用 GitHub API 补全）。
3. 更新 `versions.lock`（`artifact`、`upstream`、`sources`）。
4. 从新 tag 的 `packages/*.cmake` 重新生成 `libmpv-dependencies.md`，并对照 `mpv.cmake` / `ffmpeg.cmake` 更新构建参数与许可证说明。
5. 运行 `scripts/fetch-libmpv.ps1`、`scripts/package-sources.ps1 -VerifyOnly`，并用 `spikes/mpv-native-view` 做一次播放回归。
6. 更新 `THIRD_PARTY_NOTICES.md` 与 `licenses/`（许可证文本随 commit 变化时），并按
   `licenses/libmpv-static/manifest.json` 刷新静态依赖许可证清单与哈希。

## 与早期方案的区别

Phase 0 早期曾搭过自建 libmpv / FFmpeg 的流水线（`scripts/build-libmpv.ps1`、`third_party/BUILDING.md`、`third_party/patches/`）。改为使用预编译包后，这些文件已删除；`scripts/package-sources.ps1` 改为归档预编译包对应的源码与构建脚本。
