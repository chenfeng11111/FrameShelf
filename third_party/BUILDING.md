# 自建 libmpv / FFmpeg 构建说明

本文件随 `dist/sources/` 源码包一并分发，说明如何从 `third_party/versions.lock`
固定的源码版本与参数复现随 FrameShelf 分发的 `libmpv-2.dll` 及其依赖 DLL。

> 当前状态：脚本、版本锁定与许可材料已就绪；**本机尚未实际构建出 libmpv-2.dll**
> （本机 `C:\msys64` 只有基础 MSYS2，没有 MINGW64 工具链）。因此
> `target/libmpv/` 暂不存在，`versions.lock` 中的产物 SHA-256 均为 `TBD`，
> 需在装好工具链并成功构建后回填。

## 1. 固定版本

| 组件 | 版本 | 提交（解引用 tag 后的 commit） | 源码归档 |
| --- | --- | --- | --- |
| mpv | v0.42.0（2026-11-05 发布） | `b0841e8c4d156b8403dc1876c4cbd9011eb583f3` | `mpv-v0.42.0.tar.gz`（GitHub tag 归档，tag 对象 `b985c3634ef056b185e3f13c7ac597b3611f5774`） |
| FFmpeg | n9.1（2026-11-20 发布） | `74e4393595cf2b5857f0da925c4e0dd74ea306e5` | `ffmpeg-9.1.tar.xz`（ffmpeg.org 官方发布包，tag 对象 `9d106a4c5a139fac2a62c349817017191217a9d8`） |

源码归档的实际 SHA-256 以 `third_party/versions.lock` 的 `sourceSha256` 为准，
`scripts/build-libmpv.ps1` 与 `scripts/package-sources.ps1` 下载后都会校验。

## 2. 工具链要求（MSYS2 MINGW64 路线）

- Windows 10 2004+ / Windows 11 x64
- [MSYS2](https://www.msys2.org/)（默认安装到 `C:\msys64`，可用 `MSYS2_ROOT` 或
  `build-libmpv.ps1 -Msys2Root` 指定其他位置）
- MINGW64 子系统（`MSYSTEM=MINGW64`）中的：
  - `gcc` / `g++`（MinGW-w64，需支持 C++20，`cpp_std=c++20`）
  - `meson >= 1.3.0`（mpv 0.42.0 `meson.build` 要求）
  - `ninja`、`pkg-config`、`python3`（mpv 构建脚本需要）、`nasm`（FFmpeg 汇编）
  - `make`、`patch`、`git`、`curl`、`tar`、`xz`、`gzip`
  - pkg-config 模块：`libplacebo >= 7.387.0`、`libass >= 0.12.2`（mpv 0.42.0 硬依赖）
- 构建脚本自身依赖 Windows 自带的 PowerShell 5.1+、`curl.exe`、`tar.exe`、`cargo`。

在「MSYS2 MINGW64」终端中安装（脚本不会自动装包）：

```bash
pacman -Syu
# 若提示关闭终端，关闭后重新打开「MSYS2 MINGW64」再执行：
pacman -S --needed --noconfirm git curl tar xz gzip make patch diffutils \
  mingw-w64-x86_64-toolchain mingw-w64-x86_64-meson mingw-w64-x86_64-ninja \
  mingw-w64-x86_64-pkgconf mingw-w64-x86_64-python mingw-w64-x86_64-nasm \
  mingw-w64-x86_64-libplacebo mingw-w64-x86_64-libass
```

缺少上述任何工具或 pkg-config 模块时，`scripts/build-libmpv.ps1` 会打印缺失项与
上述安装命令并以退出码 1 结束，不会尝试下载或编译。

## 3. 构建步骤

```powershell
# 1) 构建 libmpv-2.dll 及依赖 DLL -> target/libmpv/
powershell -ExecutionPolicy Bypass -File scripts\build-libmpv.ps1

# 2) 归档对应源码、构建说明、补丁与许可证 -> dist/sources/
powershell -ExecutionPolicy Bypass -File scripts\package-sources.ps1

# 3) 构建应用并组装便携目录 -> dist/FrameShelf/
powershell -ExecutionPolicy Bypass -File scripts\build.ps1

# 4) 运行构建产物
powershell -ExecutionPolicy Bypass -File scripts\run.ps1
```

`build-libmpv.ps1` 的工作目录与输出全部位于已被 `.gitignore` 忽略的 `target/` 下：

- `target/libmpv-work/downloads/`：按锁文件校验过的源码归档缓存（`-Clean` 可清除）
- `target/libmpv-work/src/`：每次构建重新解压的 mpv / FFmpeg 源码树
- `target/libmpv-work/build-ffmpeg/`、`ffmpeg-prefix/`：FFmpeg 构建树与安装前缀
- `target/libmpv-work/build-mpv/`：mpv Meson 构建树
- `target/libmpv-work/stage/`：暂存的 `libmpv-2.dll` 及传递依赖 DLL
- `target/libmpv/`：最终产物目录，包含 `libmpv-2.dll`、依赖 DLL、
  `SHA256SUMS.txt` 与 `BUILD-INFO.txt`

## 4. 固定构建参数

### FFmpeg（`scripts/build-libmpv.ps1` 内）

```text
--prefix=<target/libmpv-work/ffmpeg-prefix>
--enable-gpl --disable-version3 --disable-nonfree
--enable-shared --disable-static
--disable-autodetect
--disable-programs --disable-doc --disable-debug
--enable-network
--enable-d3d11va --enable-d3d12va --enable-dxva2
--enable-w32threads
--extra-cflags="-ffile-prefix-map=<ffmpeg-src>=ffmpeg"
```

- `--enable-gpl` 且不带 `--enable-version3`：产物按 GPLv2+（GPL-2.0-or-later）
  提供；不带 `--enable-nonfree`，不存在不可再分发的 nonfree 组件。
- `--disable-autodetect` 避免除上述声明外的外部库被环境自动带入，保证可复现。
- 以共享库（`avcodec-*.dll` 等）安装到 `ffmpeg-prefix/bin`，构建 mpv 时通过
  `PKG_CONFIG_PATH` 与 `PATH` 使用；这些 DLL 会随 `libmpv-2.dll` 一并进入
  `target/libmpv/`。

### mpv（Meson）

```text
--buildtype=release --default-library=shared
-Dgpl=true -Dlibmpv=true -Dcplayer=false
-Dbuild-date=false -Dtests=false
-Dmanpage-build=disabled -Dhtml-build=disabled -Dpdf-build=disabled
-Dlua=disabled -Djavascript=disabled -Dcplugins=disabled
-Dcdda=disabled -Ddvda=disabled -Ddvdnav=disabled
-Dlibarchive=disabled -Dlibbluray=disabled -Dlibcurl=disabled
-Dsubrandr=disabled -Duchardet=disabled -Dzimg=disabled
-Dvapoursynth=disabled -Drubberband=disabled -Dlcms2=disabled -Djpeg=disabled
```

- `-Dgpl=true -Dlibmpv=true` 产出 GPLv2+ 的 `libmpv-2.dll`。
- `-Dbuild-date=false` 不写入编译时间戳，配合固定的 `-ffile-prefix-map` 降低构建漂移。
- `-Dcplayer=false` 只构建库目标，不构建 `mpv.exe`。
- 运行时 DLL 依赖由脚本在 MSYS2 中用 `ldd` 递归收集（跳过 Windows 系统 DLL），
  复制到 `target/libmpv/`，并在 `SHA256SUMS.txt` 记录哈希。

## 5. 补丁

补丁放在 `third_party/patches/<mpv|ffmpeg>/`，以 `patch -p1` 应用；登记规则见
`third_party/patches/README.md`。当前没有补丁。

## 6. 产物哈希回填与校验

成功构建后 `target/libmpv/SHA256SUMS.txt` 与终端输出会给出每个 DLL 的 SHA-256。
需人工把 `libmpv-2.dll`（以及关键依赖 DLL，如 `avcodec-*.dll`）的哈希回填到
`third_party/versions.lock` 对应组件的 `artifacts[].sha256`（替换 `TBD`），并重新运行
`scripts/package-sources.ps1` 使源码包含最新锁文件。未实际构建前不得填写任何猜测哈希。

## 7. 源码提供（GPLv2+ 合规）

- `scripts/package-sources.ps1` 按 `versions.lock` 下载并校验 mpv / FFmpeg 源码归档，
  连同本文件、`build-libmpv.ps1`、`versions.lock`、`patches/`、`licenses/` 归档到
  `dist/sources/`，并生成 `README.md` 与 `SHA256SUMS`。
- 支持 `-CacheDir`（或 `FRAMESHELF_SOURCE_CACHE`）复用已校验的源码缓存，
  `-VerifyOnly` 可在发布前校验现有源码包与清单一致性。
- 发布 `dist/FrameShelf/` 时须同时提供 `dist/sources/`（或等效的书面源码提供方式），
  并保证源码版本、提交、补丁与随包 `libmpv-2.dll` 一一对应。
- mpv / FFmpeg 的许可证原文位于 `licenses/mpv/`、`licenses/ffmpeg/`，并会随
  `scripts/build.ps1` 复制进 `dist/FrameShelf/licenses/`。
