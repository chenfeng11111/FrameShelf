# 更新系统说明

FrameShelf 以 **GitHub Releases** 为发布源，客户端内置检查、下载、校验、替换与重启流程。代码主要集中在：

- `crates/frameshelf-update/`：清单解析、签名校验、WinHTTP 下载、系统代理检测、zip 解压校验、更新助手（`--apply-update`）。
- `crates/frameshelf-release-signer/`：发布用 Ed25519 密钥生成 / 清单签名 / 验签工具。
- `crates/frameshelf-ui/src/app_state/update.rs` 与 `dialogs/mod.rs`：更新状态机与更新弹窗。
- `crates/frameshelf-app/src/update_backend.rs`：把更新 crate 接入 UI。
- `scripts/package-release.ps1`、`scripts/installer.iss`、`scripts/fetch-mediainfo.ps1`、`.github/workflows/release.yml`：发布流水线。

## 1. 版本号规范

- 面向用户、Cargo、tag、更新清单和构建产物统一使用**三段式版本**：`major.minor.patch`（大版本-小版本-修复版本），例如 `1.0.0`、`1.1.0`、`1.10.0`。
  - **大版本（major）**：不兼容改动或重大里程碑；递增时 `minor` 与 `patch` 归零。
  - **小版本（minor）**：新增功能，向后兼容；递增时 `patch` 归零。
  - **修复版本（patch）**：问题修复，不新增功能；仅在 `patch` 位加一。
- 版本号唯一来源是 `Cargo.toml` 的 `workspace.package.version`；`crates/frameshelf-core/src/version.rs` 负责解析与比较。
- `crates/frameshelf-app/build.rs` 由 `CARGO_PKG_VERSION` 自动生成 exe 版本资源，不再有硬编码 `app.rc` 版本号。
- 发布 tag 固定为 `v<major>.<minor>.<patch>`（如 `v1.0.0`）。

## 2. 发布流程（版本号驱动）

`.github/workflows/release.yml` 在 `main` 分支推送（涉及 `Cargo.toml`、`Cargo.lock`、crate 清单、依赖锁、脚本、发布说明或 workflow 本身）以及手动 `workflow_dispatch` 时运行：

1. 从 `Cargo.toml` 读取三段式版本号，得到目标 tag（如 `v1.0.0`）。
2. 检查该版本 Release 是否已存在：
   - **不存在 → `release` 模式**：完整构建、校验、生成更新包与签名，并自动创建 tag 和 GitHub Release；
   - **已存在 → `warm` 模式**：只做一次 release 构建预热依赖缓存，不发布（用于依赖升级但版本号未变的提交）。
3. 纯业务代码提交不会触发该 workflow（`paths` 未命中）；下次版本号提交发布时会一并编译最新代码。

发版步骤：

1. 修改 `Cargo.toml` 中的 `version = "<major>.<minor>.<patch>"`（例如 `1.1.0`）。
2. 在 `docs/releases/v<version>.md` 写更新说明（可选，会写入 `latest.json` 的 `notes`）。
3. 提交并推送到 `main`：`git push origin main`。
4. workflow 自动构建、签名，并创建 tag `v<version>` 与 GitHub Release（不再需要手动推送 tag）。

缓存策略：

- `Swatinem/rust-cache@v2`（`shared-key: windows-release`，`cache-on-failure: true`）缓存 Rust 依赖与编译产物。
- `actions/cache@v4` 缓存 `target/libmpv`、`target/mediainfo-cache`、`target/mediainfo`、`dist/sources`。
- 同一 `concurrency` 组串行执行，避免两次 main 构建并行抢缓存。

## 3. 发布资产

每次 Release 包含：

| 资产 | 说明 |
| --- | --- |
| `FrameShelf-<version>-win64-setup.exe` | Inno Setup 安装包，按用户安装到 `%LOCALAPPDATA%\Programs\FrameShelf`（无需管理员权限，方便应用内更新） |
| `FrameShelf-<version>-win64.zip` + `.sha256` | 便携完整包（含 `sources/`） |
| `FrameShelf-<version>-win64-update.zip` | 自动更新载荷：`frameshelf.exe` + DLL + 许可证文本 + `files.sha256`，**不含 `sources/`** |
| `latest.json` | 更新清单（`version` 为三段式版本号；`assets[].files` 为目标文件列表，用于增量更新） |
| `latest.json.sig` | 更新清单的 Ed25519 签名（十六进制文本） |
| `FrameShelf-<version>-sources.tar.gz` | 对应源码归档（GPL 源码提供） |

`latest.json` 默认地址（不消耗 GitHub API 速率限制，只指向最新正式 Release）：

```text
https://github.com/chenfeng11111/FrameShelf/releases/latest/download/latest.json
```

## 4. 签名密钥

客户端内置 Ed25519 公钥，位于 `crates/frameshelf-update/src/lib.rs` 的 `UPDATE_PUBLIC_KEY_HEX`。
私钥只放在 GitHub 仓库 Secrets 的 `UPDATE_SIGNING_KEY`（十六进制 32 字节种子），不要提交进仓库。workflow 的 job 声明了 `environment: release`，因此既可以配置为 **Repository secret**，也可以配置为 **release 环境 secret**（Settings → Environments → release，需同时配置必需审核人，否则环境会被自动创建为无保护状态）。签名私钥只注入「Package release artifacts」这一个 step，不会进入构建步骤或依赖的 build script；手动触发（`workflow_dispatch`）只能从 `main` 分支发布。

生成新密钥对：

```powershell
cargo run -q -p frameshelf-release-signer -- keygen
```

输出两行：

```text
UPDATE_PUBLIC_KEY_HEX=<公钥>
UPDATE_SIGNING_KEY=<私钥>
```

把 `UPDATE_PUBLIC_KEY_HEX` 写入 `crates/frameshelf-update/src/lib.rs`（并发布新版客户端），把 `UPDATE_SIGNING_KEY` 添加为 GitHub Actions Repository Secret。轮换密钥时需先发布带新公钥的客户端版本，再切换 CI Secret。

手动签名：

```powershell
$env:UPDATE_SIGNING_KEY = '<私钥>'
cargo run -q --release -p frameshelf-release-signer -- sign publish\latest.json publish\latest.json.sig
```

## 5. 客户端更新流程

1. 启动约 3 秒后在后台静默检查（设置项 `autoCheckUpdate` 默认开启），也可在「关于」→「检查更新」手动触发；若设置中记录了 `skippedVersion`，自动检查会忽略该版本。
2. 读取 `latest.json` 与 `latest.json.sig`，校验 Ed25519 签名，解析三段式版本并与当前版本比较（`1.10.0 > 1.9.0`）。
3. 有新版本时弹出更新窗口，展示版本号、发布时间、包大小与更新说明；可「立即更新 / 稍后 / 跳过此版本」。
4. 下载到 `%LOCALAPPDATA%\FrameShelf\updates\<version>\update.zip.part`，完成后校验大小与 SHA-256（失败时切换清单中的下一个镜像/地址重试），可取消。写入过程中一旦累计字节数超过清单声明的大小就立即中止，不会写满磁盘。
   - 若清单的 `assets[].files` 提供目标版本完整文件列表（路径、大小、SHA-256），客户端优先走增量更新：对照当前安装目录逐文件校验，未变化的文件直接硬链接/复制到暂存目录，只通过 HTTP Range 从更新 zip 中读取变化的条目（见下节）。
   - 增量下载失败（例如服务器/镜像不支持 Range、更新包缺少条目或哈希不匹配）时自动回退为完整 zip 下载。
5. 解压到 `updates\<version>\stage\FrameShelf\`，校验 `files.sha256` 逐文件哈希，拒绝未登记文件、路径穿越与符号链接。
6. 用户点击「重启并安装」：暂存的新版 `frameshelf.exe` 复制到 `updates\<version>\apply\frameshelf.exe` 作为更新助手，以 `--apply-update` 启动。目标目录、暂存目录与**已签名更新清单及签名**写入 `updates\apply-request.json`；助手先用客户端内置公钥重新验证清单签名、核对版本，再按签名清单中的 `assets[].files` 逐文件校验暂存目录（旧清单无文件列表时核对 zip SHA-256 后由助手自行重新解压）。路径只会是发起更新的 `frameshelf.exe` 所在目录，校验完成后写入 `updates\apply-ready` 握手文件，主程序确认握手成功后才同步保存设置并退出。
7. 主程序握手成功后保存设置并退出；助手等待旧进程退出后先在安装目录旁准备 `FrameShelf.new-<时间戳>`（载荷副本 + 安装目录中载荷之外内容的副本，载荷按签名清单重新校验），再把安装目录改名为同级临时 `FrameShelf.old-<时间戳>`、新目录改名为安装目录，然后把旧版本目录移入安装目录内保存为 `FrameShelf.old-<时间戳>`（安装目录内已有的旧备份先移到新安装目录顶层，不会被嵌套复制），随后启动新版并观察 30 秒；若新版立即异常退出则把旧目录改回原位并重启旧版。切换前会登记 HKCU RunOnce 恢复项，若助手在两次改名之间崩溃/断电，下次登录自动把同级的 `FrameShelf.old-*` 改回原位并启动旧版；成功后清除该项。
   - 安装目录里**不在载荷中的内容一律保留**（卸载程序 `unins000.*`、`sources/`、用户自建文件与目录），同名目录逐项合并，载荷文件优先；与载荷同名的旧文件或类型冲突的旧目录保留在旧版本备份中；安装目录内已有的 `FrameShelf.old-*` 备份不会复制进新版本。
   - 目录联接与符号链接不会被跟随复制，链接本身保留在 `.old-*` 备份里，并在 `apply.log` 中记录；存在链接或同名冲突时，该备份标记为 `preserve=1`，永不自动清理。
8. 旧版本备份目录（位于安装目录内：`FrameShelf.old-*`）在更新成功后**保留 1 天**（新版有问题时可手动回退：把当前安装目录内的 `FrameShelf.old-<时间戳>` 移到安装目录外，再把当前安装目录改名移走，最后把该备份目录改回安装目录名），仅在安装目录完整且清单哈希校验通过后，到期才由启动清理删除。启动时若发现安装目录缺失而存在同级的 `.old-*`（切换中断），会自动把旧版本改回原位；残留的 `.new-*` / `.failed-*` 只是副本，会被清理（更新助手运行期间不做任何清理）。
9. 资源库和 `settings.json` 位于安装目录之外，不会被修改；即使资源库放在安装目录内，它也会作为载荷之外的内容被保留。

### 增量更新

- `scripts/package-release.ps1` 会把更新载荷的完整文件清单写入 `latest.json` 的 `assets[].files`（随清单一起由 Ed25519 签名保护），无需额外发布资产。
- 客户端在 `crates/frameshelf-update/src/incremental.rs` 中筛选变化的文件，通过 HTTP `Range` 请求（每个缓存块 256 KiB）随机读取更新 zip 的对应条目，并在写入暂存目录时逐文件校验大小与 SHA-256；未变化文件优先硬链接复用。
- 旧的更新清单没有 `files` 字段时仍按原流程完整下载，保持向后兼容。增量模式只信任签名清单中的逐文件哈希，因此不依赖完整 zip 的 SHA-256；失败时回退到完整下载。
- 进度条在增量模式下按实际需要读取的变化条目显示：总大小是本次实际需要读取的块字节数（含 zip 目录等少量元数据），不会再用完整更新包大小作为分母；同时显示速度、剩余时间、已处理文件数、当前文件，以及复用的未变化文件数。

### 系统代理

更新下载全部通过 WinHTTP：

- 读取当前用户系统代理（`HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride`），开启时通过 `WINHTTP_OPTION_PROXY` 显式使用该代理与绕过列表；
- 未开启显式代理时使用 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`，由 Windows 自动处理 PAC / WPAD 配置；
- 支持环境变量 `FRAMESHELF_PROXY`（或 `HTTPS_PROXY`）覆盖，优先级最高。

### GitHub 镜像与调试参数

- `FRAMESHELF_GITHUB_MIRROR`：GitHub 镜像前缀（例如 `https://gh-proxy.com/`），会改写清单里的 `https://github.com/...` 下载地址，优先走镜像，失败再回退直连。
- `FRAMESHELF_UPDATE_MANIFEST` 或 `--update-manifest <路径|URL>`：覆盖清单地址，便于本地联调/测试。
- `--update-auto`：无窗口执行「检查 → 下载 → 校验 → 启动更新助手 → 退出」，用于端到端脚本测试；会打印 `[update] ...` 日志。
- `--version`：输出三段式版本，例如 `FrameShelf 1.0.0`。
- `--apply-update ...`：更新助手内部参数（普通用户无需手动调用）。参数不完整或不合法时程序直接报错退出，不会进入正常启动流程。

## 6. 本地端到端测试

`scripts/test-update-e2e.ps1`：

1. 复制当前构建的 `frameshelf.exe` 构造“旧版安装目录”。
2. 构造带标记文件的“新版”更新 zip 与 `files.sha256`，生成并签名本地 `latest.json`（版本号高于当前版本，如 `99.8.0`）。
3. 先验证错误哈希的清单会失败且不修改安装目录。
4. 再运行 `--update-manifest <本地清单> --update-auto`，验证目录切换、重启、载荷之外文件的保留、备份目录的保留与 `apply.log`；其中正向用例的清单带 `files` 文件列表，会走增量暂存流程，负向用例走完整下载流程。

运行方式（需要 `UPDATE_SIGNING_KEY`）：

```powershell
$env:UPDATE_SIGNING_KEY = '<私钥>'
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\test-update-e2e.ps1 -ExePath target\debug\frameshelf.exe
```

## 7. 数据兼容性

`settings.json` 新增字段：

- `autoCheckUpdate`（bool，默认 `true`）：是否在启动后自动检查更新；旧版设置缺少该字段时按 `true` 处理。
- `skippedVersion`（string，可选）：用户选择跳过的版本号（如 `1.1.0`）；为空/空白时读取后被清洗为 `null` 且不写回。

其余设置字段、资源库格式与既有兼容性契约不变。
