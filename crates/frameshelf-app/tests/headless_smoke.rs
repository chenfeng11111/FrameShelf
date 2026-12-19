//! Rune headless 冒烟测试：用 `rune::Runtime` 渲染主窗口三栏占位视图并断言元素树与状态。

use frameshelf_ui::app_state::AppState;
use frameshelf_ui::views::main_window;
use rune::{Color, Env, Runtime};

const WINDOW: (f32, f32) = (1280.0, 800.0);

fn runtime() -> Runtime<AppState> {
    let mut rt = Runtime::new(
        AppState::default(),
        main_window,
        WINDOW,
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt
}

fn pane_fill(rt: &Runtime<AppState>, key: &str) -> Color {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.fill)
        .unwrap_or_else(|| panic!("missing element {key}"))
}

#[test]
fn main_window_renders_three_panes_and_chinese_text() {
    let rt = runtime();

    // presented() returns drawn rect `[x, y, w, h]` in logical points and effective opacity.
    let left = rt.presented("pane-left").expect("left pane").0;
    let center = rt.presented("pane-center").expect("center pane").0;
    let right = rt.presented("pane-right").expect("right pane").0;

    for (name, rect) in [
        ("pane-left", left),
        ("pane-center", center),
        ("pane-right", right),
    ] {
        assert!(
            rect[2] > 0.0 && rect[3] > 0.0,
            "{name} has empty rect {rect:?}"
        );
        assert!(
            rect[0] >= 0.0 && rect[1] >= 0.0,
            "{name} starts outside the window: {rect:?}"
        );
        assert!(
            rect[0] + rect[2] <= WINDOW.0,
            "{name} overflows window width: {rect:?}"
        );
        assert!(
            rect[1] + rect[3] <= WINDOW.1,
            "{name} overflows window height: {rect:?}"
        );
    }
    assert!(
        left[0] < center[0] && center[0] < right[0],
        "three columns in order: {left:?} {center:?} {right:?}"
    );
    assert!(rt.find("pane-left").is_some());
    assert!(rt.find("pane-center").is_some());
    assert!(rt.find("pane-right").is_some());

    let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.contains("FrameShelf · Rune 界面原型")),
        "title text missing: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("浏览区")),
        "center heading missing: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("缩略图")),
        "Chinese body text missing: {texts:?}"
    );
}

#[test]
fn pressing_a_pane_updates_state_and_highlight() {
    let mut rt = runtime();
    assert_eq!(rt.state.active_pane, 0);

    let center_before = pane_fill(&rt, "pane-center");

    rt.click("pane-right");
    assert_eq!(rt.state.active_pane, 2);

    rt.click("pane-center");
    assert_eq!(rt.state.active_pane, 1);

    let center_after = pane_fill(&rt, "pane-center");
    assert_ne!(
        center_before, center_after,
        "active pane should change fill colour after click"
    );
}
