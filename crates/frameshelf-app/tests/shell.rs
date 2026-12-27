//! 应用壳层：空状态三栏布局与关于对话框。

mod common;
use common::*;

use frameshelf_ui::app_state::AppState;

#[test]
fn empty_state_renders_columns_and_new_library_dialog_validates() {
    let mut rt = runtime_with(AppState::default());
    let left = rt.presented("pane-left").expect("left").0;
    let center = rt.presented("pane-center").expect("center").0;
    let right = rt.presented("pane-right").expect("right").0;
    assert!(left[0] < center[0] && center[0] < right[0]);
    assert!(elem_text(&rt, "app-title").unwrap_or_default().is_empty());
    assert!(text_exists(&rt, "尚未打开资源库"));
    assert!(rt.find("empty-new-library").is_some());
    assert!(rt.find("empty-open-library").is_some());
    assert_eq!(rt.window_title(), Some("FrameShelf"));

    rt.click("toolbar-new-library");
    frame(&mut rt);
    assert!(rt.find("dialog-new-library").is_some());
    rt.click("dialog-ok");
    frame(&mut rt);
    assert!(
        elem_text(&rt, "new-library-error")
            .unwrap_or_default()
            .contains("请选择资源库文件夹")
    );
    rt.click("dialog-cancel");
    frame(&mut rt);
    assert!(rt.find("dialog-new-library").is_none());
}

#[test]
fn about_dialog_shows_version_license_and_third_party_links() {
    let mut rt = runtime_with(AppState::default());
    rt.click("toolbar-about");
    frame(&mut rt);
    assert!(rt.find("dialog-message").is_some());
    assert!(
        elem_text(&rt, "dialog-message-title")
            .unwrap_or_default()
            .contains("关于 FrameShelf")
    );
    let body = elem_text(&rt, "dialog-message-body").unwrap_or_default();
    for needle in [
        env!("CARGO_PKG_VERSION"),
        "GPL-2.0-or-later",
        "mpv",
        "FFmpeg",
        "https://github.com/mpv-player/mpv",
        "https://github.com/FFmpeg/FFmpeg",
        "THIRD_PARTY_NOTICES.md",
        "sources/",
    ] {
        assert!(
            body.contains(needle),
            "about body missing {needle:?}: {body}"
        );
    }
    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| m.kind == frameshelf_ui::app_state::MessageKind::Info)
    );
    rt.click("dialog-message-ok");
    frame(&mut rt);
    assert!(rt.state.message.is_none());
}
