//! Rune headless smoke test for the main window empty state.

use frameshelf_ui::app_state::AppState;
use rune::Env;

#[test]
fn main_window_empty_state_renders_three_columns() {
    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 800.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(AppState::default())
        .headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("pane-left").is_some());
    assert!(rt.presented("pane-center").is_some());
    assert!(rt.presented("pane-right").is_some());
    assert!(rt.find("toolbar-new-library").is_some());
    assert!(rt.find("toolbar-open-library").is_some());
    assert!(rt.find("status-bar").is_some());
}
