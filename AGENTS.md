# Agent 约定

## Worktree 测试

在 git worktree 中执行 `cargo test` 前先启用共享构建缓存：

```powershell
. .\scripts\worktree-env.ps1 -WriteCargoConfig
```

脚本会把 `CARGO_TARGET_DIR` 指向主工作树的 `target/`，并在当前 worktree 生成本地 `.cargo/config.toml`（已被 gitignore），避免每个 worktree 从头编译全部依赖。只设置当前会话时可省略 `-WriteCargoConfig`。

## 版本号与发版

FrameShelf 版本号格式为 `major.minor.patch`（大版本-小版本-修复版本）：

- **大版本（major）**：不兼容改动或重大里程碑。
- **小版本（minor）**：新增功能，向后兼容。
- **修复版本（patch）**：问题修复，不新增功能。

当用户说「提交一个新的大版本 / 小版本 / 修复版本」时，自动按以下规则递增版本号：

- 大版本：`major + 1`，`minor = 0`，`patch = 0`
- 小版本：`minor + 1`，`patch = 0`
- 修复版本：`patch + 1`

发版操作：

1. 更新 `Cargo.toml` 的 `[workspace.package].version`，并同步 `Cargo.lock` 中 workspace 各 crate 的版本号。
2. 在 `docs/releases/v<version>.md` 写更新说明。
3. 只提交版本与说明相关文件，提交信息为 `发布 v<version>`；不要把无关的临时调试改动带入发布提交。
4. 如需推送，由用户明确指示后再执行 `git push origin main`。
