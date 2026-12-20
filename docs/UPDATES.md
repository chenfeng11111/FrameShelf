# 更新系统说明

FrameShelf 以 **GitHub Releases** 为发布源，客户端内置检查、下载、校验、替换与重启流程。代码主要集中在：

- `crates/frameshelf-update/`：清单解析、签名校验、WinHTTP 下载、系统代理检测、zip 解压校验、更新助手（`--apply-update`）。
- `crates/frameshelf-release-signer/`：发布用 Ed25519 密钥生成 / 清单签名 / 验签工具。
- `crates/frameshelf-ui/src/app_state/update.rs` 与 `dialogs/mod.rs`：更新状态机与更新弹窗。
- `crates/frameshelf-app/src/update_backend.rs`：把更新 crate 接入 UI。
- `scripts/package-release.ps1`、`scripts/installer.iss`、`scripts/fetch-mediainfo.ps1`、`.github/workflows/release.yml`：发布流水线。

## 1. 版本号规范

- 面向用户、tag、更新清单和构建产物统一使用**两位式版本**：`major.minor`，例如 `1.0`、`1.1`、`1.10`。
- Cargo 内部仍要求三段式 SemVer，`Cargo.toml` 的 `workspace.package.version` 写作 `1.0.0`（patch 固定为 `0`）；`crates/frameshelf-core/src/version.rs` 负责取 `major.minor` 作为展示版本。
- `crates/frameshelf-app/build.rs` 由 `CARGO_PKG_VERSION` 自动生成 exe 版本资源，不再有硬编码 `app.rc` 版本号。
- 发布 tag 固定为 `v<major>.<minor>`（如 `v1.0`），CI 会校验 tag 与 `Cargo.toml` 的 `major.minor` 一致。

发版流程：

1. 修改 `Cargo.toml` 中的 `version = "<major>.<minor>.0"`。
2. 在 `docs/releases/v<major>.<minor>.md` 写更新说明（可选，会写入 `latest.json` 的 `notes`）。
3. 提交并打 tag：`git tag v<major>.<minor>`，推送到 GitHub（`git push github v<major>.<minor>`）。
4. GitHub Actions 自动构建并创建 Release（非 draft / 非 prerelease）。

## 2. 发布资产

每次 Release 包含：

| 资产 | 说明 |
| --- | --- |
| `FrameShelf-<ver>-win64-setup.exe` | Inno Setup 安装包，按用户安装到 `%LOCALAPPDATA%\Programs\FrameShelf`（无需管理员权限，方便应用内更新） |
| `FrameShelf-<ver>-win64.zip` + `.sha256` | 便携完整包（含 `sources/`） |
| `FrameShelf-<ver>-win64-update.zip` | 自动更新载荷：`frameshelf.exe` + DLL + 许可证文本 + `files.sha256`，**不含 `sources/`** |
| `latest.json` | 更新清单 |
| `latest.json.sig` | 更新清单的 Ed25519 签名（十六进制文本） |
| `FrameShelf-<ver>-sources.tar.gz` | 对应源码归档（GPL 源码提供） |

`latest.json` 默认地址（不消耗 GitHub API 速率限制，只指向最新正式 Release）：

```text
https://github.com/chenfeng11111/FrameShelf/releases/latest/download/latest.json
```

## 3. 签名密钥

客户端内置 Ed25519 公钥，位于 `crates/frameshelf-update/src/lib.rs` 的 `UPDATE_PUBLIC_KEY_HEX`。
私钥只放在 GitHub 仓库 Secrets 的 `UPDATE_SIGNING_KEY`（十六进制 32 字节种子），不要提交进仓库。

生成新密钥对：

```powershell
cargo run -q -p frameshelf-release-signer -- keygen
```

输出两行：

```text
UPDATE_PUBLIC_KEY_HEX=<公钥>
UPDATE_SIGNING_KEY=<私钥>
```

把 `UPDATE_PUBLIC_KEY_HEX` 写入 `crates/frameshelf-update/src/lib.rs`（并发布新版客户端），把 `UPDATE_SIGNING_KEY` 添加为 GitHub Actions Secret。轮换密钥时需先发布带新公钥的客户端版本，再切换 CI Secret。

手动签名：

```powershell
$env:UPDATE_SIGNING_KEY = '<私钥>'
cargo run -q --release -p frameshelf-release-signer -- sign publish\latest.json publish\latest.json.sig
```

## 4. 发布流水线

`.github/workflows/release.yml` 在推送 `v*` tag 时运行（`windows-latest`）：

1. 校验 tag 与 Cargo 版本（两位式）。
2. `scripts/fetch-libmpv.ps1`、`scripts/fetch-mediainfo.ps1` 获取固定版本原生依赖并校验哈希。
3. `scripts/build.ps1 -Zip` 构建 `dist/FrameShelf/`、源码归档与便携 zip。
4. `scripts/verify-release.ps1` 校验许可证与发布材料。
5. 安装 Inno Setup，运行 `scripts/package-release.ps1` 生成更新包、`latest.json`、签名与安装包。
6. `gh release create` 上传 `publish/` 下全部资产。

本地复现（需要已执行过 `scripts/build.ps1 -Zip` 与 `scripts/fetch-mediainfo.ps1`）：

```powershell
# 本地验证可先不签名
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -SkipSign -SkipInstaller
```

> 正式发布必须提供 `UPDATE_SIGNING_KEY`；未签名或签名错误的清单会被客户端拒绝。

## 5. 客户端更新流程

1. 启动约 3 秒后在后台静默检查（设置项 `autoCheckUpdate` 默认开启），也可在「关于」→「检查更新」手动触发；若设置中记录了 `skippedVersion`，自动检查会忽略该版本。
2. 读取 `latest.json` 与 `latest.json.sig`，校验 Ed25519 签名，解析两位式版本并与当前版本比较（`1.10 > 1.9`）。
3. 有新版本时弹出更新窗口，展示版本号、发布时间、包大小与更新说明；可「立即更新 / 稍后 / 跳过此版本」。
4. 下载到 `%LOCALAPPDATA%\FrameShelf\updates\<version>\update.zip.part`，完成后校验大小与 SHA-256（失败时切换清单中的下一个镜像/地址重试），可取消。
5. 解压到 `updates\<version>\stage\FrameShelf\`，校验 `files.sha256` 逐文件哈希，拒绝未登记文件、路径穿越与符号链接。
6. 用户点击「重启并安装」：暂存的新版 `frameshelf.exe` 复制到 `updates\<version>\apply\frameshelf.exe` 作为更新助手，以 `--apply-update` 启动。
7. 主程序同步保存设置后退出；助手等待旧进程退出，将安装目录改名为 `FrameShelf.old-<时间戳>`，把暂存目录移入安装目录，启动新版；若新版启动后立即异常退出则自动回滚旧目录并重启旧版。
8. 下次启动清理旧的 `FrameShelf.old-*` 与过期更新目录。资源库和 `settings.json` 位于安装目录之外，不会被修改。

### 系统代理

更新下载全部通过 WinHTTP：

- 读取当前用户系统代理（`HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyEnable` / `ProxyServer` / `ProxyOverride`），开启时通过 `WINHTTP_OPTION_PROXY` 显式使用该代理与绕过列表；
- 未开启显式代理时使用 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`，由 Windows 自动处理 PAC / WPAD 配置；
- 支持环境变量 `FRAMESHELF_PROXY`（或 `HTTPS_PROXY`）覆盖，优先级最高。

### GitHub 镜像与调试参数

- `FRAMESHELF_GITHUB_MIRROR`：GitHub 镜像前缀（例如 `https://gh-proxy.com/`），会改写清单里的 `https://github.com/...` 下载地址，优先走镜像，失败再回退直连。
- `FRAMESHELF_UPDATE_MANIFEST` 或 `--update-manifest <路径|URL>`：覆盖清单地址，便于本地联调/测试。
- `--update-auto`：无窗口执行「检查 → 下载 → 校验 → 启动更新助手 → 退出」，用于端到端脚本测试；会打印 `[update] ...` 日志。
- `--version`：输出两位式版本，例如 `FrameShelf 1.0`。
- `--apply-update ...`：更新助手内部参数（普通用户无需手动调用）。

## 6. 本地端到端测试思路

1. 准备“旧版”安装目录（可用当前 `dist\FrameShelf` 复制到临时目录）。
2. 构造“新版”更新包：复制安装目录，修改文件/版本，生成 `FrameShelf/files.sha256` 并打成包含 `FrameShelf/` 根目录的 zip。
3. 生成 `latest.json`（版本号高于旧版，`url` 指向本地 zip 路径或本地 HTTP 地址，填 `size` 与 `sha256`），并用 `frameshelf-release-signer sign` 生成 `.sig`。
4. 运行旧版：`frameshelf.exe --update-manifest <latest.json> --update-auto`，等待退出后验证：
   - 安装目录中 `frameshelf.exe` 已替换为新版且版本号变化；
   - `FrameShelf.old-*` 被清理；
   - 隔离的 `LOCALAPPDATA` 下 `settings.json` 与夹具资源库内容未被修改；
   - 应用正常重启（单实例锁已释放）。

## 7. 数据兼容性

`settings.json` 新增字段：

- `autoCheckUpdate`（bool，默认 `true`）：是否在启动后自动检查更新；旧版设置缺少该字段时按 `true` 处理。
- `skippedVersion`（string，可选）：用户选择跳过的两位式版本号；为空/空白时读取后被清洗为 `null` 且不写回。

其余设置字段、资源库格式与既有兼容性契约不变。
