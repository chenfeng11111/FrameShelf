//! FrameShelf Rune 界面层：界面状态、视图函数、组件、弹窗、主题与快捷键路由。

pub mod app_state;
pub mod components;
pub mod dialogs;
pub mod layout;
pub mod services;
pub mod shortcuts;
pub mod theme;
pub mod thumbs;
pub mod views;

/// Setup hook: capture Rune's waker so background mailbox posts wake the UI.
fn app_setup(s: &mut app_state::AppState, waker: rune::Waker) {
    s.set_waker(waker);
}

/// Build an `AppSpec` with the UI poll hook installed.
pub fn app_spec(
    title: &'static str,
    size: (f32, f32),
    init: fn() -> app_state::AppState,
    min_size: Option<(f32, f32)>,
) -> rune::AppSpec<app_state::AppState> {
    rune::AppSpec::<app_state::AppState> {
        min_size,
        setup: Some(app_setup),
        poll: Some(poll_app),
        on_key: Some(shortcuts::app_on_key),
        ..rune::AppSpec::new(title, size, init, views::main_window)
    }
}

/// Poll hook: drains background updates and handles timed UI work.
pub fn poll_app(s: &mut app_state::AppState, now: f64, tx: &mut rune::Tx) -> bool {
    s.poll_ui(now, tx)
}

/// Poll hook for the duplicate-videos shared window: drains background updates and polls the
/// duplicate window's preview player without touching primary-window-only work.
pub fn poll_duplicates_window(s: &mut app_state::AppState, now: f64, tx: &mut rune::Tx) -> bool {
    s.poll_duplicate_window_ui(now, tx)
}
