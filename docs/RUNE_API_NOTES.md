# Rune API 核实笔记（固定 revision）

> 记录日期：2026-12-19
> 核实对象：`anomalyco/rune` 的 `dev` 分支固定 revision
> **固定 revision：`60cc4d6173295bc40ed772d48fe60587ee4b1669`**（短 sha `60cc4d61`，提交标题 `chore(docs): regenerate docs/api-index.md (#10108)`）
> 本地核实用 checkout：`C:\Users\chenf\AppData\Local\Temp\opencode\rune`（临时目录，不属于仓库；下文源码路径均相对于该 Rune 仓库根）
> 辅助索引：Rune 仓库自带的 `docs/api-index.md`（由 `scripts/gen-api-index.py` 生成，共 1959 条 `El` / `Cx` / `Tx` / `App` / `AppSpec` 公共条目）。

本文件只记录**在固定 revision 的源码中实际找到并核对过**的 API。未找到的条目在文末单独列出，不臆造。

---

## 1. 依赖接入与 pin 状态

### 1.1 当前接入方式

- 根 `Cargo.toml` 的 `[workspace.dependencies]`：

  ```toml
  rune = { git = "https://github.com/anomalyco/rune", rev = "60cc4d6173295bc40ed772d48fe60587ee4b1669" }
  ```

- `crates/frameshelf-app/Cargo.toml` 与 `crates/frameshelf-ui/Cargo.toml` 使用 `rune.workspace = true`（默认 features 全部开启，含 `headless`）。
- `.rune-pin.json`（由 `rune pins sync` 生成）：

  ```json
  {
    "repo": "https://github.com/anomalyco/rune",
    "rev": "60cc4d6173295bc40ed772d48fe60587ee4b1669",
    "required_patches": []
  }
  ```

- **`[patch.crates-io]`：此 revision 不需要任何条目。**
  - Rune 根 `Cargo.toml` 中没有 `[patch.crates-io]` 表（整个文件仅出现 `rune-patch` crate 名）。
  - `README.md` 明确写明："Rune ships zero vendored crates and requires no `[patch.crates-io]` entries in downstream workspaces."
  - `crates/rune/README.md` 的 "Depending on Rune" 同样写明 "requires no `[patch.crates-io]` entries"。
  - `rune pins sync --dry-run` 输出 `would pin Rune 60cc4d617329 (0 patch(es))`，同步后 `.rune-pin.json` 的 `required_patches` 为 `[]`。若以后的 revision 新增必需 patch，`rune pins sync` 会自动写入根 `Cargo.toml` 的 `[patch.crates-io]`。
- Rune 自身唯一的额外 git 依赖是 `psychoscript = { git = "https://github.com/anomalyco/psychoscript", rev = "8e22e3f360341c831c7483b6fa3589da310fd180" }`（`Cargo.toml` 的 `[workspace.dependencies]`），走同一个 GitHub 域名，镜像改写规则同样生效。

### 1.2 github.com 不可达时的拉取办法（不持久化）

本机 `~/.cargo/config.toml` 已配置 `net.git-fetch-with-cli = true`。仓库内 `Cargo.toml` / `Cargo.lock` 保持规范地址 `https://github.com/anomalyco/rune`；执行 cargo / rune 命令时用进程级环境变量让 git 走镜像（不改全局或仓库 git config）：

```powershell
$env:GIT_CONFIG_COUNT = "1"
$env:GIT_CONFIG_KEY_0 = "url.https://gh-proxy.com/https://github.com/.insteadOf"
$env:GIT_CONFIG_VALUE_0 = "https://github.com/"
```

- `gh-proxy.com` 镜像实测可用（`git ls-remote` 与 `git clone --depth 1 --branch dev` 均成功）；`ghproxy.net` 的 `git ls-remote` 可用，但克隆时返回 HTTP 502，后续以 `gh-proxy.com` 为准。
- 环境变量只影响当前 shell 进程及其子进程，不写入任何 git 配置文件。
- **优先走系统代理**：本机 Windows 系统代理为 `127.0.0.1:7897`（`HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings` 的 `ProxyServer`）。git / cargo / curl 都不会自动读取它，需要显式指定；设置进程级环境变量后直连 GitHub 正常（`git ls-remote` 实测通过）：

  ```powershell
  $env:HTTPS_PROXY = "http://127.0.0.1:7897"
  ```

  直连可用时不需要上面的镜像改写；镜像只作为代理不可用时的退路。`scripts/fetch-libmpv.ps1` 与 `scripts/package-sources.ps1` 接受 `-Proxy` 参数（或 `FRAMESHELF_PROXY` / `HTTPS_PROXY` 环境变量）。

### 1.3 Pin 更新方法

工具：`rune pins`（`rune --version` = `rune 0.0.1`；帮助见 `crates/rune-cli/src/args/help.rs`）。

`rune pins sync` 的行为（源码依据：`crates/rune-cli/src/pins_sync/mod.rs` 文件头注释与 `plan_sync_with_cargo`）：

1. 将 workspace 中每个成员 manifest 以及 `[workspace.dependencies]`、`[patch.*]` 里的 `anomalyco/rune` git 依赖改写为规范 URL `https://github.com/anomalyco/rune` 与一个 40 位 commit sha；
2. 按 Rune 根 `Cargo.toml` 增删根 `Cargo.toml` 的 `[patch.crates-io]` 中 Rune 要求的条目（保留应用自有 patch）；
3. 在 workspace 根 `Cargo.toml` 旁写 `.rune-pin.json`（字段 `repo` / `rev` / `required_patches`，格式由 `crates/rune-cli/src/pins.rs` 的 `RunePin::render` 定义）；
4. 运行 `cargo metadata` 刷新 `Cargo.lock`（`--no-lock` 可跳过）。
5. 若没有任何成员 pin `anomalyco/rune` git 依赖（例如只写了镜像 URL 或 path 依赖），会报错退出。

更新步骤：

```powershell
# 0) 若 github.com 不可达，先设置 1.2 节的环境变量；并准备目标 revision 的 Rune checkout
#    （git clone --depth 1 --branch dev <镜像地址> <dir>；若目标 rev 不是 HEAD 需确保 checkout 含该 rev）
# 1) 先预览
rune pins sync --rune-manifest <rune-checkout>\Cargo.toml --rev <40位sha> --dry-run
# 2) 实际同步：改写依赖 rev、写 .rune-pin.json、刷新 Cargo.lock
rune pins sync --rune-manifest <rune-checkout>\Cargo.toml --rev <40位sha>
# 3) 只校验 pin 是否一致（rune pins check 等价于 rune check --pins-only）
rune check --pins-only --rune-manifest <rune-checkout>\Cargo.toml
# 4) 编译校验（不需要加 --rune-manifest）
cargo check --workspace
```

说明：

- `--rune-manifest <本地 Rune checkout 的根 Cargo.toml>` 用于读取目标 rev 的必需 patch 列表（通过 `git show <rev>:Cargo.toml`；不带 `--rev` 时用 checkout 的 HEAD 解析目标 rev）；不传它时 `rune pins sync` 会从 `anomalyco/rune` 线上抓取该 rev 的根 `Cargo.toml`。
- 本仓库本次实际执行：`rune pins sync --rune-manifest C:\Users\chenf\AppData\Local\Temp\opencode\rune\Cargo.toml --rev 60cc4d6173295bc40ed772d48fe60587ee4b1669`，输出 `updated .rune-pin.json`、`refreshing Cargo.lock`、`rune pins sync: Rune 60cc4d617329 (0 patch(es))`，退出码 0。
- `rune check --pins-only --rune-manifest ...` 输出 `rune check: Rune pins agree`，退出码 0。
- 升级后如 Cargo 报 `Patch ... was not used`，需对齐 `Cargo.lock`（见 `crates/rune/README.md` "Bumping Rune"）。
- 也可用 `rune pins sync --from-peer <path>` 从另一个工程复制 rev；`rune pins check` 是 `rune check --pins-only` 的别名（`crates/rune-cli/src/args/help.rs`）。

---

## 2. API 清单（逐条源码核实）

以下路径均相对于 Rune checkout 根。未特别说明时，条目已由 `rune` crate 顶层重导出（`crates/rune/src/lib.rs`）。

### 2.1 应用入口、AppSpec 与视图函数签名

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `rune::run` | 运行应用，直到退出；顶层重导出：`run, run_with, run_windows, run_windows_with, ...` | `crates/rune/src/lib.rs:291-293` |
| `AppSpec<S>` | 字段：`title: Cow<'static, str>`、`size: (f32, f32)`、`min_size: Option<(f32, f32)>`、`init: fn() -> S`、`view: fn(&S, &mut Cx<S>) -> El`、`scenes: &'static [(&'static str, fn(&mut S))]`、`fonts: &'static [&'static [u8]]`、`families: (&'static str, &'static str)`、`setup: Option<fn(&mut S, Waker)>`、`poll: Option<fn(&mut S, f64, &mut Tx) -> bool>`、`on_key: Option<fn(&mut S, &KeyEvent, &mut Tx) -> bool>` | `crates/rune-host/src/app/spec.rs:9-52` |
| `AppSpec::new` | `pub fn new(title: impl Into<Cow<'static, str>>, size: (f32, f32), init: fn() -> S, view: fn(&S, &mut Cx<S>) -> El) -> Self`；其余字段用 `..AppSpec::new(..)` 省略 | `crates/rune-host/src/app/spec.rs:56` |
| `AppSpec::with_init` / `with_state` / `without_init` | 需要捕获环境或预构造状态时使用：`with_init(self, init: impl FnOnce() -> S + 'static) -> App<S>`、`with_state(self, state: S) -> App<S>`、`without_init(title, size, view) -> Self` | `crates/rune-host/src/app/spec.rs:85,98,107` |
| 视图函数签名 | `fn(&S, &mut Cx<S>) -> El`（`AppSpec.view` 字段类型；`Runtime::new` 也要求同样的 `view` 函数指针） | `crates/rune-host/src/app/spec.rs:23`；`crates/rune-runtime/src/runtime.rs:447` |
| 视图辅助函数 | `text(content: impl IntoTextStr) -> El`、`row() -> El`、`col() -> El`、`el() -> El`；由 `rune` 顶层导出（`rune::{col, el, row, text}`） | `crates/rune-el/src/el.rs:60,447,452,458` |
| `App::new` / `App::run` | `App::new(spec: AppSpec<S>) -> Self`；`App::run(self)` 运行到退出 | `crates/rune-host/src/app.rs:333`；`crates/rune-host/src/app/run.rs:292` |
| `App::on_ready` | `pub fn on_ready(self, f: impl FnMut(&WindowHandle) + 'static) -> Self`，原生窗口创建后首帧就绪时调用一次（非可视启动工作放这里） | `crates/rune-host/src/app/hooks.rs:671` |
| `AppSpec.poll` | `Option<fn(&mut S, f64, &mut Tx) -> bool>`，每帧开始以自启动以来的秒数（headless 下为虚拟时钟）调用，返回 `true` 表示状态变化 | `crates/rune-host/src/app/spec.rs:46-48` |
| `AppSpec::scenes` | `&'static [(&'static str, fn(&mut S))]`，命名场景，配合 `--scene` / headless 快照 | `crates/rune-host/src/app/spec.rs:24-26` |
| `Cx::system_dark` | `pub fn system_dark(&self) -> bool`（主题亮暗） | `crates/rune-el/src/runtime/cx.rs:638` |
| `Cx::window_size` | `pub fn window_size(&self) -> (f32, f32)`，视图提交时窗口内容尺寸（逻辑点） | `crates/rune-el/src/runtime/cx/window.rs:161` |

本仓库 `crates/frameshelf-app/src/main.rs` 使用：`rune::run(AppSpec::<AppState> { ..AppSpec::new("FrameShelf", (1280.0, 800.0), AppState::default, main_window) })`；`crates/frameshelf-ui/src/views/mod.rs` 中的 `main_window(s: &AppState, cx: &mut Cx<AppState>) -> El` 即视图函数。

### 2.2 El 构建器与主题 token

源码依据均在 `crates/rune-el/src/` 与 `crates/rune-core/src/tok.rs`；完整列表可查 `docs/api-index.md` 的 `## El` 节。

| API | 签名 | 源码依据 |
| --- | --- | --- |
| `El::key` | `pub fn key(mut self, key: impl IntoMemoKey) -> Self` | `crates/rune-el/src/el.rs:685` |
| `El::child` | `pub fn child(mut self, child: El) -> Self` | `crates/rune-el/src/el.rs:705` |
| `El::children` | `pub fn children(self, children: impl IntoIterator<Item = El>) -> Self` | `crates/rune-el/src/el.rs:718` |
| `El::role` / `El::label` | `pub fn role(self, role: &'static str) -> Self`；`pub fn label(self, label: impl Into<String>) -> Self` | `crates/rune-el/src/el/a11y/properties.rs:16,24` |
| `El::fill` | `pub fn fill(self, c: Color) -> Self` | `crates/rune-el/src/el/visuals/paint.rs:8` |
| `El::radius` | `pub fn radius(self, r: f32) -> Self` | `crates/rune-el/src/el/visuals/paint.rs:9` |
| `El::border` | `pub fn border(self, width: f32, c: Color) -> Self`（画在 border box 内侧，不占布局宽度） | `crates/rune-el/src/el/visuals/paint.rs:18` |
| `El::w` / `El::h` / `El::size` | `w(self, w: f32) -> Self`、`h(self, h: f32) -> Self`、`size(self, w: f32, h: f32) -> Self` | `crates/rune-el/src/el/layout.rs:274-276` |
| `El::w_full` / `El::h_full` | `w_full(self) -> Self`、`h_full(self) -> Self` | `crates/rune-el/src/el/layout.rs:283,307` |
| `El::grow` | `pub fn grow(self, g: f32) -> Self`，`flex: g 1 0` | `crates/rune-el/src/el/layout/spacing.rs:21` |
| `El::min_w` / `El::min_h` / `El::max_w` | `min_w(self, w: f32) -> Self`、`min_h(self, h: f32) -> Self`、`max_w(self, w: f32) -> Self` | `crates/rune-el/src/el/layout/spacing.rs:108,146,123` |
| `El::shrink` | `pub fn shrink(self) -> Self`，`flex-shrink: 1` 并降低自动 `min-width` | `crates/rune-el/src/el/layout/place.rs:156` |
| `El::padding` / `px` / `py` | `padding(self, p: f32)`、`px(self, p: f32)`、`py(self, p: f32)` | `crates/rune-el/src/el/layout/spacing.rs:22-24` |
| `El::gap` / `items_center` / `justify_center` / `center` | `gap(self, g: f32)`；`items_center(self)`（交叉轴）；`justify_center(self)`（主轴）；`center(self)`（双轴） | `crates/rune-el/src/el/layout/spacing.rs:30,49,91,34` |
| `El::font` / `El::color` | `font(self, s: TextStyle) -> Self`、`color(self, c: Color) -> Self` | `crates/rune-el/src/el/text.rs:225,235` |
| `El::wrap` | `pub fn wrap(self) -> Self`，按元素宽度换行（文本默认单行） | `crates/rune-el/src/el/text/wrap.rs:32` |
| `El::scroll` | `pub fn scroll(self, spec: ScrollSpec) -> Self`，垂直滚动视口 | `crates/rune-el/src/el/scroll.rs:35` |
| `El::focusable` / `checked` / `disabled` | `focusable(self, enabled: bool)`、`checked(self, on: bool)`、`disabled(self, disabled: bool)` | `crates/rune-el/src/el/focus.rs:753`；`crates/rune-el/src/el/a11y/properties.rs:81,458` |
| `El::on_press` | `pub fn on_press<M>(self, handler: impl IntoPressHandler<M>) -> Self`；支持 `|s: &mut S|`、`|s: &mut S, tx: &mut Tx|` 闭包（把默认 `"group"` 角色提升为 `"button"`） | `crates/rune-el/src/el/handlers/press_drag.rs:35` |
| `El::on_hover` | `pub fn on_hover<S: 'static>(self, f: impl Fn(&mut S) + 'static) -> Self` | `crates/rune-el/src/el/layout/pointer.rs:253` |
| `El::on_drag` | `pub fn on_drag<S: 'static>(self, f: impl Fn(&mut S, &mut Drag, &mut Tx) + 'static) -> Self` | `crates/rune-el/src/el/handlers/press_drag.rs:223` |
| `El::on_key` | `pub fn on_key<S: 'static>(self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static) -> Self` | `crates/rune-el/src/el/focus.rs:245` |
| `El::on_key_preview` | `pub fn on_key_preview<S: 'static>(self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static) -> Self`，从根向内、在焦点控件处理前预览 key-down | `crates/rune-el/src/el/focus.rs:293` |
| `El::on_input_change` | `impl Fn(&mut S, &mut Tx) + 'static`，聚焦文本框内容变化后调用 | `crates/rune-el/src/el/input.rs:309` |
| 主题 `tok::theme(dark)` | `pub fn theme(dark: bool) -> Theme` | `crates/rune-core/src/tok.rs:229` |
| `tok::accent(i, dark)` | `pub fn accent(i: usize, dark: bool) -> Color` | `crates/rune-core/src/tok.rs:273` |
| `tok::Theme` 字段 | `bg: Color`、`card: Color`、`text`、`text_secondary` 等（`Theme` 定义） | `crates/rune-core/src/tok.rs:209-214` |
| `tok::radius::SM` | `pub const SM: f32 = 6.0` | `crates/rune-core/src/tok.rs:25` |
| `tok::type_::{BODY, LABEL, TITLE}` | `BODY = TextStyle::new(13.0, 400.0)`、`LABEL = TextStyle::new(12.0, 500.0)`、`TITLE = TextStyle::new(13.0, 600.0)` | `crates/rune-core/src/tok.rs:196-199` |

本仓库 `views::main_window` 实际使用的 El 构建器：`col/row/text`、`key/role/label/h_full/w_full/min_h/min_w/grow/w/padding/gap/px/fill/border/radius/font/color/wrap/items_center/on_press/child`，以及 `tok::theme/accent`、`tok::radius::SM`、`type_::{TITLE, LABEL, BODY}`。

### 2.3 高频更新与派生数据：Live / LiveText / Tracked / Selector / memo / region

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `LiveText` | `pub struct LiveText`；`new(text: impl Into<Arc<str>>) -> Self`、`get(&self) -> Arc<str>`、`set(&self, text: impl Into<Arc<str>>) -> bool`、`set_instant(&self, text: impl Into<Arc<str>>) -> bool`；等值字符串不唤醒订阅者 | `crates/rune-core/src/live.rs:111,122,128,131,138` |
| `Live<T>` | `pub struct Live<T: LiveValue>`；支持 `f32`、`[f32; 2]`、`[f32; 4]`、`Color` 作为 `LiveValue`；`new(value: T) -> Self`、`set(&self, value: T) -> bool`、`get(&self) -> T`、`snap(&self, value: T) -> bool`、`smooth(&self, spring: Spring) -> Binding<T>` | `crates/rune-core/src/live.rs:189-251,270,278,303,332,336` |
| 顶层重导出 | `pub use live::{Live, LiveRev, LiveShape, LiveText, Tween};`，另有 `pub mod live` | `crates/rune/src/lib.rs:607,809-812` |
| `El::live_opacity` | `pub fn live_opacity(self, value: impl Into<Binding<f32>>) -> Self`，直接绑定不重建/不重排 | `crates/rune-el/src/el.rs:582` |
| `El::live_offset` | `pub fn live_offset(self, value: impl Into<Binding<[f32; 2]>>) -> Self` | `crates/rune-el/src/el.rs:586` |
| `El::live_scale` | `pub fn live_scale(self, value: impl Into<Binding<f32>>) -> Self` | `crates/rune-el/src/el.rs:596` |
| `El::live_text` | `pub fn live_text(self, value: &LiveText) -> Self`，在固定布局框内绘制最新文本，不重建视图/不重排兄弟 | `crates/rune-el/src/el/text/effects.rs:28` |
| `El::live_text_reflow` | 同上，尺寸/基线变化时原地重新测量布局（仍不调用 `view`） | `crates/rune-el/src/el/text/effects.rs`（`docs/api-index.md` 索引条目） |
| `Tx::live_only` | `pub fn live_only(&mut self)`，处理器只改了 `Live` 值或不影响视图状态时，跳过重跑视图与布局 | `crates/rune-el/src/el/tx.rs:603` |
| `Tracked<T>` | `pub struct Tracked<T>`；`new(value: T) -> Self`、`Tracked::set(this: &mut Self, value: T) -> bool`（`T: PartialEq`，等值不递增版本）、`Tracked::touch(&Self)`、`Tracked::untracked(&Self) -> &T`、`Tracked::version(&Self) -> u64`；实现 `Deref`/`DerefMut`（`&mut` 借用即算写入并递增版本） | `crates/rune-core/src/tracked.rs:190-267,375,384` |
| `TrackedToken` / `Reads` / `tracked_reads` | `TrackedToken::record(self)`；`Reads::changed(&self) -> bool`；`tracked_reads<R>(f: impl FnOnce() -> R) -> (R, Reads)` | `crates/rune-core/src/tracked.rs:295-319,660-695,727` |
| 顶层重导出 | `pub use tracked::{Reads, Tracked, TrackedToken, tracked_reads};` | `crates/rune/src/lib.rs:1008` |
| `Selector<T>` | `pub struct Selector<T>`；`computed(compute: impl Fn() -> T + 'static) -> Self`、`computed_named(...)`、`get(&self, compute: impl FnOnce() -> T) -> Rc<T>`、`get_or_compute(&self, key: impl Hash, compute: impl FnOnce() -> T) -> Rc<T>`、`get_eq(...)`、`read(&self) -> Rc<T>`、`revision(&self) -> u64` | `crates/rune-core/src/selector.rs:125,201,215,428,466,472,478` |
| `Selector` 重导出 | `rune::Selector`、`rune::SelectorInvalidator`（`pub use rune_core::{..., Selector, SelectorInvalidator, ...}`） | `crates/rune/src/lib.rs:814-822` |
| `memo` | `pub fn memo(id: impl IntoMemoKey, version: impl Hash, build: impl FnOnce() -> El) -> El`；版本未变时复用原子树（含节点 id、布局、`Live` 订阅） | `crates/rune-el/src/memo.rs:645` |
| `region` / `region_with` | `pub fn region(id: impl IntoMemoKey, build: impl FnOnce() -> El) -> El`：按闭包内读取的 `Tracked`/`Cx` 布局与光标读自动失效，未变化则不重新 build；`region_with(id, inputs: impl Hash, build)` 额外按 `inputs` 失效 | `crates/rune-el/src/memo/region.rs:32,43` |
| 顶层重导出 | `pub use memo::{IntoMemoKey, RegionSubscription, RegionToken, RetainedFallbackReason, RetainedKey, RetainedRegion, RetainedStats, memo, region, region_with};` | `crates/rune/src/lib.rs:616-619` |

使用要点（来自 `crates/rune-el/src/memo/region.rs:22-28`、`crates/rune-core/src/tracked.rs:190-194`、`crates/rune/README.md` "Core model"）：

- `region` 内显示的状态必须经 `Tracked` 读取，否则其变化不会被感知；`region` 也追踪闭包内的 `Tracked` 读与 `Cx::layout`/`Cx::window_size`/`Cx::caret` 读。
- `memo` 不追踪内部 `Tracked` 读，是否重建只由 `id + version`（及窗口环境）决定。
- 大量行时优先 `El::virtual_rows`，每行内用 `memo`/`region` 缓存。

### 2.4 虚拟化列表：virtual_rows / virtual_cols / virtual_grid / virtual_items / virtualize

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `El::virtual_rows` | `pub fn virtual_rows<S: 'static>(self, count: usize, estimated_row_height: f32, key: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static, build: impl Fn(&S, usize) -> El + 'static) -> Self`；`count` 行，第 `i` 行 key 为 `key(s, i)`、由 `build(s, i)` 构建；只挂载视口+overscan 内的行；纯滚动走 `CommitKind::Remount` 不重跑 `view`；示例用 `col().scroll(ScrollSpec{..}).child(col().growth(GrowthSpec::default()).virtual_rows(...))` | `crates/rune-el/src/el/virtual_rows/builders.rs:80-111` |
| `El::virtual_cols` | `pub fn virtual_cols<S: 'static>(self, count: usize, estimated_col_width: f32, key: ..., build: ...) -> Self`；水平虚拟化，放在 `scroll_x`/`scroll_xy` 视口内 | `crates/rune-el/src/el/virtual_rows/builders.rs:129-164` |
| `El::virtual_grid` | `pub fn virtual_grid<S: 'static>(self, count: usize, cell_size: (f32, f32), key: ..., build: ...) -> Self`；垂直 `scroll` 或 `scroll_xy` 视口内的二维换行网格，列数默认按可用宽度自动计算（缩放/换列不重新 key），也支持 `.virtual_grid_cols(cols)` 固定列数 | `crates/rune-el/src/el/virtual_rows/builders.rs:166-215` |
| `El::virtualize` | `pub fn virtualize(self, estimated_row_height: f32) -> Self`，对 growth stack 内已 keyed 的子行做窗口化 | `crates/rune-el/src/el/virtual_rows/builders.rs:38` |
| `El::virtual_items` | `pub fn virtual_items(mut self, source: Rc<dyn VirtualItems>) -> Self`；面向 2D 画布/节点图等应用自行管理可见集的场景；元素不能有直接子节点、不能与 `virtualize`/`virtual_rows` 同用 | `crates/rune-el/src/el/items.rs:44-110` |
| `VirtualItems` trait | `pub trait VirtualItems: 'static { fn version(&self) -> u64; fn keys(&self) -> Vec<String>; fn build(&self, key: &str) -> El; fn mount_budget(&self) -> Option<usize> { None } fn mount_priority(&self, _key: &str) -> f32 { 0.0 } }` | `crates/rune-el/src/el/items.rs:24-65` |
| 相关辅助 | `virtual_rows_version(self, version: impl Hash)`（builders.rs:224）、`virtual_rows_append_only(self)`（:255）、`virtual_overscan(self, overscan: f32, edge: f32)`（:300）、`virtual_keep_mounted_up_to(self, cap: usize)`（:337）、`virtual_row_heights(...)`（:418）、`virtual_sticky_headers(...)`（:556）、`El::on_visible_rows` / `on_fully_visible_rows`（`docs/api-index.md`） | `crates/rune-el/src/el/virtual_rows/builders.rs` |
| `ScrollSpec` | 用于 `El::scroll(ScrollSpec { stick_bottom: ... })` | 示例见 `crates/rune-el/src/el/virtual_rows/builders.rs:88`；`rune::ScrollSpec`（`crates/rune/src/lib.rs` 重导出 `el::*`） |

> 结论：Phase 0 计划里写的 `El::virtual_rows` / `El::virtual_items` 都存在；此外还有更适合“每行 N 张卡片的缩略图网格”的 `El::virtual_grid` / `El::virtual_grid_cols`（本 revision 新发现，后续 Spike 1 可优先评估）。

### 2.5 原生视图与嵌入（libmpv 用）：native_view / native_view_under / NativeView

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `El::native_view` | `pub fn native_view(self, view: &(impl AsHostedNativeView + ?Sized)) -> Self`；在元素布局框内承载应用自有平台视图（macOS `NSView`、iOS `UIView`、**Windows `HWND`**、Linux X11/Wayland 子窗口、web `<div>`）；容器按元素位置/裁剪/圆角/透明度/绘制顺序同步，模态时隐藏，unmount 仅隐藏，最后一个克隆 drop 时销毁/释放 | `crates/rune-el/src/el/rare/native_view.rs:106-140`；`crates/rune-shell/src/native_view/mod.rs:1-21` |
| `El::native_view_under` | `pub fn native_view_under(self, view: &(impl AsHostedNativeView + ?Sized)) -> Self`；把宿主放在 Rune 画布**下方**（Windows 支持），Rune UI/边框/overlay 可画在其上；若挂的是经典 Win32 子 `HWND` 会自动退化为 Above 放置（避免黑洞） | `crates/rune-el/src/el/rare/native_view.rs:142-179`；`crates/rune-shell/src/native_view/mod.rs:314-319` |
| `NativeView` | `pub struct NativeView`（`Clone`）；`NativeView::new() -> Self` 创建空宿主容器槽；`id()`、`in_window()`、`set_occupied(occupied: bool)`、`is_occupied()`、`dcomp_visual() -> Option<*mut c_void>`、`dcomp_device()`、`dcomp_generation()` | `crates/rune-shell/src/native_view/mod.rs:198-222,261-367` |
| Windows 容器句柄获取 | `NativeView` 实现 `raw_window_handle::HasWindowHandle`（`window_handle(&self) -> Result<WindowHandle<'_>, HandleError>`）与 `HasDisplayHandle`；应用通过 `slot.window_handle()` 取得宿主**空容器**的 `HWND`，再把自有窗口（如 mpv 的 `wid`）作为其子窗口 / 交给 libmpv | `crates/rune-shell/src/native_view/mod.rs:5-8,174-177,464-471`；Windows 后端为双层 `HWND`：`crates/rune-shell/src/native_view/windows/backend.rs:1-2` |
| 顶层重导出 | `rune::NativeView`（`crates/rune/src/lib.rs:634` 的 `pub use native_view::{...}`，以及 `native_view` 模块 `crates/rune/src/native_view/mod.rs` 重导出 `rune_shell::native_view::*`） | `crates/rune/src/lib.rs:634`；`crates/rune/src/native_view/mod.rs:1-5` |
| Headless 检查 | `El::native_view` 在 headless 下照常布局，位置通过 `Runtime::native_views(&self) -> &[NativeViewDraw]` 报告（物理像素，按绘制顺序）；`NativeViewDraw` 含 `rect`、`points(scale)`、`occluders` 等 | `crates/rune-el/src/el/rare/native_view.rs:128-130`；`crates/rune-runtime/src/runtime/api/scaled_paint.rs:86-103`；`crates/rune-el/src/runtime_pods/native_view.rs:380` |
| Windows 子窗口行为 | 同进程子 `HWND` 由 Rune 同步调整大小填满容器；跨进程 `SetParent` 子窗口用 `SWP_ASYNCWINDOWPOS` 异步 resize；应在 drop 宿主槽前 reparent/close 跨进程子窗口。`NativeView::new()` 注释：目前未 `in_window` 时 `window_handle()` 返回 `Err(HandleError::Unavailable)` | `crates/rune-shell/src/native_view/mod.rs:10-21,203-210` |

> Phase 0 Spike 2 仍需实机验证：`NativeView` 容器 `HWND` 交给 libmpv `wid` 后的渲染、焦点、DPI、裁剪、多播放器与销毁释放。本 revision 只做了源码核实，**未做 libmpv 实机验证**。

### 2.6 文件拖放：on_drop_files / accepts_drag / on_drop_hover 等

全部位于 `crates/rune-el/src/el/drop.rs`：

| API | 签名 | 行号 |
| --- | --- | --- |
| `El::on_drop_files` | `pub fn on_drop_files<S: 'static>(self, f: impl Fn(&mut S, &[std::path::PathBuf], &mut Tx) + 'static) -> Self`；接收外部应用（Explorer/Finder 等）拖入的文件；支持 macOS、Windows、Wayland、X11（web 无本地路径，需用 `on_drop_file_handles`）；headless 脚本用 `drop_files` 事件 | 476 |
| `El::accepts_drag` | `pub fn accepts_drag<S: 'static>(self, accepts: impl Fn(&S, &[std::path::PathBuf]) -> bool + 'static) -> Self`；以整次拖放的全部路径决定是否接收（可读 `&S`）；与 `accepts_files`/`accepts_extensions` 合用时先跑 `accepts_drag` | 569 |
| `El::accepts_files` | `pub fn accepts_files(self, accepts: impl Fn(&std::path::Path) -> bool + 'static) -> Self` | 540 |
| `El::accepts_extensions` | `pub fn accepts_extensions(self, extensions: &[&str]) -> Self`（大小写不敏感） | 544 |
| `El::on_drop_hover` | `pub fn on_drop_hover<S: 'static>(self, f: impl Fn(&mut S, bool, &mut Tx) + 'static) -> Self`；成为拖放目标时 `true`，离开/放下/元素消失时 `false`，用于高亮覆盖层 | 581 |
| `El::on_drop_move` | `pub fn on_drop_move<S: 'static>(self, f: impl Fn(&mut S, PointerEvent, &mut Tx) + 'static) -> Self`；拖放经过时回调元素本地坐标点 | 592 |
| `El::on_drop_hover_within` | `pub fn on_drop_hover_within<S: 'static>(self, f: impl Fn(&mut S, bool, &mut Tx) + 'static) -> Self`；被动观察进入/离开自身或后代（不成为目标） | 638 |
| `El::on_drop_move_within` | `pub fn on_drop_move_within<S: 'static>(self, f: impl Fn(&mut S, PointerEvent, &mut Tx) + 'static) -> Self` | 653 |

> 任务里写的 `El::on_drop_files` / `El::accepts_drag` 均已核实存在。文档还提到 `El::on_drop_file_handles`（跨桌面+web 的 `FileHandle` 版本，见 `drop.rs:468-493` 附近文档）与 `Tx::drop_point`（查询落点）。

### 2.7 文件/文件夹对话框与系统打开

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `Tx::open_file` | `pub fn open_file<S: 'static>(&mut self, options: FileDialogOptions, on_answer: impl FnOnce(&mut S, FileDialogResult, &mut Tx) + 'static)`；处理器帧结束后显示 Open 对话框，回调在后续帧作为 action 执行；取消返回 `Ok(None)` | `crates/rune-el/src/file_dialog/tx.rs:14-32` |
| `Tx::open_files` | `pub fn open_files<S: 'static>(&mut self, options: FileDialogOptions, on_answer: impl FnOnce(&mut S, FileDialogFilesResult, &mut Tx) + 'static)`；多选文件 | `crates/rune-el/src/file_dialog/tx.rs:104` |
| `Tx::open_folder` | `pub fn open_folder<S: 'static>(&mut self, options: FileDialogOptions, on_answer: impl FnOnce(&mut S, FileDialogResult, &mut Tx) + 'static)`；选择已存在文件夹 | `crates/rune-el/src/file_dialog/tx.rs:137` |
| `Tx::open_folders` | `pub fn open_folders<S: 'static>(&mut self, options: FileDialogOptions, on_answer: impl FnOnce(&mut S, FileDialogFilesResult, &mut Tx) + 'static)`；多选文件夹 | `crates/rune-el/src/file_dialog/tx.rs:165` |
| `Tx::save_file` / `pick_file` 等 | `save_file`（:112）、`save_file_with_filter`（:119）、`pick_file`（:175）、`pick_files`（:181）、`pick_save_file`（:189） | `crates/rune-el/src/file_dialog/tx.rs` |
| `FileDialogOptions` | `pub struct FileDialogOptions`（含 `title: Cow<str>`、`.filter(name, &[ext])` 等；`Default` 可用）；结果类型 `FileDialogResult` / `FileDialogFilesResult` 由 `file_dialog.rs:9` 重导出 | `crates/rune-el/src/file_dialog.rs:9,15,166` |
| `Tx::open_path` | `pub fn open_path(&mut self, path: impl AsRef<Path>) -> Result<(), OpenPathError>`（`desktop-shell` 特性下；默认开启），用系统默认程序打开本地文件/文件夹（帧结束后执行） | `crates/rune-el/src/open_path.rs:348` |
| `Tx::reveal_path` | `pub fn reveal_path(&mut self, path: impl AsRef<Path>) -> Result<(), OpenPathError>`，在系统文件管理器（Windows 为 Explorer）中定位并选中 | `crates/rune-el/src/open_path.rs:368` |
| 顶层重导出 | `rune::{FileDialogOptions, FileDialogResult, FileDialogFilesResult, ...}` | `crates/rune/src/lib.rs` 的 `pub use file_dialog::{...}` |

> 对话框的真实弹出与中文/非阻塞行为需要原生窗口环境，headless 测试覆盖不了原生对话框本身；本 revision 只核对了签名与语义注释。

### 2.8 后台任务、latest-wins 与状态回写

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `rune::task::spawn` | `pub fn spawn<'a>(name: impl Into<Cow<'a, str>>, work: impl FnOnce() + Send + 'static) -> std::io::Result<()>`；在共享任务线程池执行，`name` 作为 Windows 线程描述 | `crates/rune-core/src/task.rs:163-180` |
| `task::spawn_background` / `spawn_after` | `spawn_background(name, work)`（后台 lane）；`spawn_after(name, delay: Duration, work)`（延迟调度） | `crates/rune-core/src/task.rs:186,204` |
| `rune::task::serve` | `pub fn serve<T: Send + 'static>(name: impl Into<String>, rx: Receiver<T>, each: impl FnMut(T) -> ControlFlow<()> + Send + 'static) -> std::io::Result<()>`；长期服务线程按序消费 `std::sync::mpsc` 消息直到 `Break` 或 sender 全部关闭 | `crates/rune-core/src/task.rs:221-228` |
| `rune::task` 重导出 | `pub use rune_core::{..., task, ...}`；另有 `task::spawn_local` 等未逐项核实 | `crates/rune/src/lib.rs:820` |
| `Latest<T>` | `pub struct Latest<T: Send + 'static>`；`new(waker: Waker) -> Self`、`debounce(self, wait: Duration) -> Self`、`request(&self, input: K, work: impl FnOnce(K) -> T + Send + 'static)`、`request_opt(...)`、`take(&self) -> Option<T>`、`is_pending()`、`has_ready()`、`set_waker(waker)`；需配合 `Waker`（如 `AppSpec::setup` 提供的 waker） | `crates/rune-core/src/latest.rs:106,446,492,510,519,659,502`；`crates/rune/src/lib.rs:600` |
| `AppHandle::update` | `pub fn update(&self, f: impl FnOnce(&mut S, &mut Tx) + Send + 'static)`，从后台线程排队更新状态 | `crates/rune-host/src/app/handle.rs:260` |
| `AppHandle::update_if` | `pub fn update_if(&self, f: impl FnOnce(&mut S, &mut Tx) -> bool + Send + 'static)`，仅当闭包返回 `true` 时提交 | `crates/rune-host/src/app/handle.rs:272` |
| `AppSpec::setup` | `Option<fn(&mut S, Waker)>`，启动时调用一次，拿到线程安全 `Waker` 供后台任务唤醒 `poll` | `crates/rune-host/src/app/spec.rs:34-37` |
| `Tx::wake_after` / `Tx::request_poll` | `wake_after(&mut self, duration: Duration)`；`request_poll(&mut self)` | `crates/rune-el/src/el/tx.rs:399,430` |

> `task::spawn` / `task::serve` 文档签名与 `AppHandle::update` / `update_if` 均已在源码核实；`Latest` 与 `Waker` 的完整 headless 集成行为未写测试验证。

### 2.9 Headless 测试入口与断言 API

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `rune::Env` | `pub struct Env { pub system_dark: bool, pub scale: f32 }`；`Env::new(system_dark: bool, scale: f32)`；`Default` = `Env::new(true, 1.0)` | `crates/rune-el/src/runtime/cx.rs:21-31`；重导出 `crates/rune/src/lib.rs:937` |
| `Runtime::new` | `pub fn new(state: S, view: fn(&S, &mut Cx<S>) -> El, viewport: (f32, f32), env: Env) -> Self`；独立 headless 运行时，使用默认内嵌字体，确定性、无窗口 | `crates/rune-runtime/src/runtime.rs:433-455` |
| `Runtime` 定义与 `state` | `pub struct Runtime<S: 'static> { pub state: S, ... }`，可直接读写 `rt.state` 断言状态 | `crates/rune-runtime/src/runtime/core_prefix/mod.rs:29-37` |
| `Runtime::frame` | `pub fn frame(&mut self, dt: f64) -> bool`；推进动画时间，执行排队处理器，状态变化时重跑视图并构建该帧 | `crates/rune-runtime/src/runtime/api/frame.rs:25-40` |
| `Runtime::settle_all` | `pub fn settle_all(&mut self)`；结束活动动画 | `crates/rune-runtime/src/runtime/api/frame.rs:250` |
| `Runtime::click` / `try_click` | `pub fn click(&mut self, key: &str)`（失败 panic）；`pub fn try_click(&mut self, key: &str) -> Result<(), ClickError>`；自动 settle+渲染、移动指针并按下/抬起，再渲染结果帧 | `crates/rune-runtime/src/runtime/api/elements.rs:64-91` |
| `Runtime::click_by_role` | `pub fn click_by_role(&mut self, role: &str, name: &str)`（另有 `try_click_by_role` / `_in` 变体） | `crates/rune-runtime/src/runtime/api/elements.rs:149-179` |
| `Runtime::find` | `pub fn find(&self, key: &str) -> Option<(f32, f32)>`（元素内可点击中心点，逻辑点）；支持 key、完整路径或 `a/b` keyed 后缀 | `crates/rune-runtime/src/runtime/api/elements.rs:34`；`crates/rune-runtime/src/runtime/elements/queries.rs:118` |
| `Runtime::presented` | `pub fn presented(&self, key: &str) -> Option<([f32; 4], f32)>`；返回上一帧绘制矩形 `[x, y, w, h]`（逻辑点）与有效不透明度 | `crates/rune-runtime/src/runtime/elements/queries.rs:223-229` |
| `Runtime::elements` / `ElementInfo` | `pub fn elements(&self) -> Vec<ElementInfo>`；`ElementInfo` 字段含 `key: Option<String>`、`path: String`、`role: &'static str`、`label: Option<String>`、`accessible_name: Option<String>`、`text: Option<String>`（文本元素显示内容）、`rect: [f32; 4]`、`visible: [f32; 4]`、`fill: Color`、`effective_fill: Option<Color>`、`focused: bool`、`memo: Option<(String, u64)>` 等 | `crates/rune-runtime/src/runtime/api/elements.rs:11`；`crates/rune-el/src/runtime/elements.rs:24-120` |
| `Runtime::find_by_role` / `find_all_by_role` | `find_by_role(&self, role: &str, name: &str) -> Result<ElementInfo, RoleQueryError>`；`find_all_by_role(...)`；按无障碍角色+计算名称定位 | `crates/rune-runtime/src/runtime/api/elements.rs:100-129` |
| `Runtime::accessibility_tree` | `pub fn accessibility_tree(&self) -> crate::a11y::TreeUpdate`；`accessibility_json(&self) -> rune_json::Value`（启用 `json` 或 `test-helpers` 时）；`a11y_json(&self) -> String` | `crates/rune-runtime/src/runtime/api/a11y.rs:120-141` |
| `Runtime::native_views` | `pub fn native_views(&self) -> &[NativeViewDraw]` | `crates/rune-runtime/src/runtime/api/scaled_paint.rs:101` |
| `Runtime::window_title` | `pub fn window_title(&self) -> Option<&str>`；由 `App::headless_runtime` 构造时从 `AppSpec` 带入 | `crates/rune-runtime/src/runtime/api/a11y.rs:97-105` |
| `App::headless_runtime` | `pub fn headless_runtime(self, size: (f32, f32), env: Env) -> Runtime<S>`；从 `App`/`AppSpec` 构造无窗口运行时（执行 `init` 与 `setup`） | `crates/rune-host/src/app/headless.rs:25` |
| `App::headless_runtime_with_on_ready` | 同上，但保留并运行 `App::on_ready`（首个 `Runtime::frame` 完成后立即运行一次） | `crates/rune-host/src/app/headless.rs:62` |
| 应用自带 headless CLI（debug 构建） | 用 `rune::run` / `App::run` 构建的 debug 程序自动带 `--snap <png>`、`--tree`、`--list-scenes`、`--list-windows`、`--script`、`--trace`、`--strip`、`--video`、`--html` 等参数；release 构建需启用 `tooling` feature | `examples/README.md` 开头；`crates/rune/Cargo.toml` 的 `tooling` / `devtools` 特性说明 |
| 本仓库示例 | `crates/frameshelf-app/tests/headless_smoke.rs`：`Runtime::new` + `rt.frame(0.0)` + `rt.presented` / `rt.find` / `rt.elements()` 断言三栏几何与中文文本 + `rt.click("pane-right")` 断言 `rt.state.active_pane` 与高亮填充色变化 | 本仓库文件 |

### 2.10 其它已顺手核实的相关 API

| 条目 | 签名 / 说明 | 源码依据 |
| --- | --- | --- |
| `App::shared_window` | `pub fn shared_window(&mut self, spec: SharedWindowSpec<S>) -> WindowHandle`；次窗口共享同一 `AppState` 与各自视图函数（主窗口 + 查重窗口候选方案） | `crates/rune-host/src/app.rs:595`；`docs/api-index.md` |
| `App::window` | `pub fn window<T: 'static>(&mut self, spec: WindowSpec<T>) -> (AppHandle<T>, WindowHandle)`；独立状态类型的普通窗口 | `crates/rune-host/src/app.rs:579` |
| `App::on_placement` | `pub fn on_placement(self, f: fn(&mut S, WindowPlacement, &mut Tx) -> bool) -> Self`；窗口移动/缩放/DPI/最大化/最小化/全屏变化时回调 | `crates/rune-host/src/window/placement.rs:152` |
| `App::window_placement` | `pub fn window_placement(self, placement: WindowPlacement) -> Self`；用之前保存的 `WindowPlacement` 恢复窗口位置 | `crates/rune-host/src/window/placement.rs:246` |
| `Tx::popup_menu` | `pub fn popup_menu<S: 'static>(&mut self, menu: PopupMenu, anchor: impl Into<PopupAnchor>, on_pick: impl FnOnce(&mut S, Option<&str>, &mut Tx) + 'static)`；帧结束后弹出原生菜单 | `crates/rune-el/src/popup_menu/mod.rs:98` |
| `Tx::set_title` | `pub fn set_title(&mut self, title: impl Into<String>)` | `crates/rune-el/src/el/tx/window.rs:152` |
| `Pixels::new` / `from_rgba` / `from_rgba_gpu_only` / `from_shared` | `pub fn new() -> Pixels`、`pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Pixels`、`from_rgba_gpu_only(width, height, rgba)`、`from_shared(width, height, rgba: Arc<[u8]>) -> Pixels` | `crates/rune-image/src/pixels.rs:358,367,388,430`；重导出 `crates/rune/src/lib.rs:668` |
| `Pixels::with_rgba` / `size` / `to_rgba` | `pub fn with_rgba<R>(&self, f: impl FnOnce(u32, u32, &[u8]) -> R) -> Option<R>`、`size(&self) -> (u32, u32)`、`to_rgba(&self) -> Option<(u32, u32, Vec<u8>)>` | `crates/rune-image/src/pixels.rs:613,654,699` |
| `Pixels::replace` | **未找到**：`crates/rune-image/src/pixels.rs` 中没有 `replace` 方法，也没有别名；目前可见的构造/更新入口为 `from_rgba` / `from_rgba_gpu_only` / `from_shared` / `with_rgba` 等（`docs/api-index.md` 的 `El` 节有 `El::pixels` / `El::pixels_fit` 等绑定方法，未逐条展开）。计划文档 §2.3 中 "`Pixels::replace`" 在本 revision **不存在**，实现图片加载时需改用上述构造 API 并配合 `ImageCache`/重新绑定策略。 | `crates/rune-image/src/pixels.rs` 全部 `pub fn` 列表（358-728） |

---

## 3. 未找到 / 未验证项

- **`Pixels::replace`：未找到**（见 2.10）。`ImageCache::rgba_into` 在 `examples/README.md` 的 `matched` 条目被提及，但未进一步核对源码签名。
- **`El::native_view` 的实际 Windows/libmpv 嵌入效果：未验证**（仅源码核实；需要 native 窗口与 libmpv 构建产物，属于 Phase 0 Spike 2）。
- **`El::on_drop_files` / `accepts_drag` / `Tx::open_files` / `Tx::open_folder` / `Tx::open_path` / `reveal_path` 的原生运行时行为：未验证**（仅源码核实；无头脚本可注入 `drop_files` 事件，但 Explorer 真实拖放、Windows 文件对话框与默认程序打开需要实机验证）。
- **`rune-kit` 组件（`Tree`/`FileTree`/`Table`/`SplitView`/`Dialog`/`Select` 等）：本次未逐项核实**。只确认了仓库中存在 `crates/rune-kit`（默认 features：`syntax`、`studio`；另有 `table`、`menu`、`shell-layout`、`extra-widgets`、`zoom-pan`、`media-viewer`、`sortable` 等可选 feature，见 `crates/rune-kit/Cargo.toml`），尚未接入本仓库依赖，也未在源码中逐条验证组件 API。
- **中文文本渲染质量（无头 PNG / 实机 IME）：未验证**。headless 冒烟测试只断言了 `ElementInfo.text` 中存在中文文本且三栏几何正确，没有对字形渲染/输入法做像素或交互断言。
- **`rune dev` 热补丁**：本机 `dx` 未安装，`rune doctor` 提示 `rune dev` 会退化为 watch-and-restart；本次未使用 `rune dev`。
- **Rune 其它示例（`settings`、`video-player`、`drop-files`、`electron-port`、`kit-gallery` 等）**：仅阅读了 `examples/README.md` 索引及 `hello` / `todo` 源码，未逐个深入阅读示例实现。

---

## 4. 主要参考文件（Rune checkout 内）

- `README.md`（依赖声明、无 `[patch.crates-io]`、Windows MSVC 工具链说明）
- `crates/rune/README.md`（"Depending on Rune"、"From a mirror or without network"、"Bumping Rune"、核心模型与布局规则）
- `examples/README.md`（全部示例与 headless 命令索引）
- `examples/hello/src/main.rs`、`examples/todo/src/main.rs`（最小应用与 headless 测试写法）
- `docs/api-index.md`（`El`/`Cx`/`Tx`/`App`/`AppSpec` 公共 API 平铺索引，含源码文件:行号）
- `crates/rune-cli/src/pins_sync/mod.rs`、`crates/rune-cli/src/pins.rs`、`crates/rune-cli/src/args/help.rs`（pin 同步/校验实现与帮助）
- `crates/rune-host/src/app/spec.rs`、`crates/rune-host/src/app/headless.rs`、`crates/rune-host/src/app/handle.rs`、`crates/rune-host/src/app/hooks.rs`
- `crates/rune-runtime/src/runtime.rs`、`crates/rune-runtime/src/runtime/api/{frame,elements,a11y,scaled_paint}.rs`、`crates/rune-runtime/src/runtime/elements/queries.rs`
- `crates/rune-el/src/el.rs`、`crates/rune-el/src/el/{drop,scroll,input,focus}.rs`、`crates/rune-el/src/el/virtual_rows/builders.rs`、`crates/rune-el/src/el/items.rs`、`crates/rune-el/src/el/rare/native_view.rs`、`crates/rune-el/src/file_dialog/tx.rs`、`crates/rune-el/src/file_dialog.rs`、`crates/rune-el/src/open_path.rs`、`crates/rune-el/src/memo.rs`、`crates/rune-el/src/memo/region.rs`
- `crates/rune-core/src/live.rs`、`crates/rune-core/src/tracked.rs`、`crates/rune-core/src/selector.rs`、`crates/rune-core/src/latest.rs`、`crates/rune-core/src/task.rs`、`crates/rune-core/src/tok.rs`
- `crates/rune-shell/src/native_view/mod.rs`、`crates/rune-shell/src/native_view/windows/backend.rs`
- `crates/rune-image/src/pixels.rs`
