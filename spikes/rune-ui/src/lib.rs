//! Phase 0 Spike 1：Rune 基础 UI 能力验证（假浏览界面）。
//!
//! 独立 Cargo workspace，固定 `rune` revision；tests/spike.rs 通过 `headless()` 构造
//! 带 `poll` 与共享窗口支持的 headless `Runtime<AppState>`。

pub mod ratios;
pub mod state;
pub mod thumbs;
pub mod view;

pub use state::{AppState, DIALOG_KEY, ITEM_COUNT, SECOND_WINDOW_KEY, app_on_key, poll_thumbs};
pub use view::{WINDOW_SIZE, main_window, second_window};

use rune::{App, AppSpec, Env, Runtime, TextEdit};

/// 构建应用规格：主窗口视图、`poll`（回收缩略图结果）、窗口级 `on_key`（记录未被控件消费的键）、
/// 最小窗口尺寸与 `--scene` 场景。
pub fn spec(title: &'static str, size: (f32, f32)) -> AppSpec<AppState> {
    AppSpec::<AppState> {
        min_size: Some((640.0, 480.0)),
        poll: Some(poll_thumbs),
        on_key: Some(app_on_key),
        scenes: &[
            ("default", |_: &mut AppState| {}),
            ("thumbs", |s: &mut AppState| s.prime_thumbs_sync(90)),
            ("modal", |s: &mut AppState| s.open_dialog()),
            ("modal-remembered", |s: &mut AppState| {
                s.dialog_sizes.insert(DIALOG_KEY.into(), (620.0, 460.0));
                s.open_dialog();
            }),
            ("rename", |s: &mut AppState| {
                s.selected = Some(6);
                s.rename_edit = TextEdit::new("海边日落 4K");
                s.rename_target = Some(6);
                s.prime_thumbs_sync(90);
            }),
            ("search", |s: &mut AppState| {
                s.search_edit = TextEdit::new("海边日落");
                s.search_submitted = Some("海边日落".into());
                s.last_action = "搜索：海边日落".into();
                s.prime_thumbs_sync(90);
            }),
            ("scrolled", |s: &mut AppState| {
                s.selected = Some(1234);
                s.left_ratio = 0.30;
                s.right_ratio = 0.30;
                s.persist_layout();
                s.prime_thumbs_sync(90);
            }),
        ],
        ..AppSpec::new(title, size, AppState::default, main_window)
    }
}

pub fn app(title: &'static str, size: (f32, f32)) -> App<AppState> {
    App::new(spec(title, size))
}

/// 测试用 headless 运行时（`App::headless_runtime`：带 `setup/poll/on_key` 与共享窗口支持）。
pub fn headless(size: (f32, f32)) -> Runtime<AppState> {
    app("FrameShelf · Spike 1", size).headless_runtime(size, Env::new(true, 1.0))
}
