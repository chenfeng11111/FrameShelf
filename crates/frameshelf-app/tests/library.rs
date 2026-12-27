//! 资源库创建、打开失败处理与损坏旧库确认重建。

mod common;
use common::*;

use std::fs;
use std::path::PathBuf;

use frameshelf_ui::app_state::AppState;

#[test]
fn new_library_dialog_creates_and_opens_library_and_reports_open_failure() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("NewLibrary");
    fs::create_dir_all(&folder).unwrap();
    let mut rt = runtime_with(AppState::default());
    rt.click("toolbar-new-library");
    frame(&mut rt);
    rt.update(|s, _| s.set_new_library_folder(folder.to_string_lossy().into_owned()));
    rt.frame(0.0);
    assert!(rt.find("dialog-new-library").is_some());
    rt.click("dialog-ok");
    wait_until(&mut rt, "new library opened", |s| s.has_library());
    assert!(folder.join(".frameshelf").join("library.json").is_file());
    assert_eq!(rt.state.library.display_name, "NewLibrary");
    assert!(rt.state.dialog.is_none());
    assert_eq!(elem_text(&rt, "app-title").as_deref(), Some("NewLibrary"));
    assert_eq!(rt.window_title(), Some("FrameShelf"));

    // Opening a plain folder (not a library) fails gracefully with an error.
    let plain = temp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    let baseline_generation = rt.state.library.generation;
    rt.update(|s, _| s.open_library_async(plain.to_string_lossy().into_owned(), None));
    wait_until(&mut rt, "open failure message", |s| {
        s.library.generation > baseline_generation && !s.is_busy() && s.message.is_some()
    });
    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| { m.kind == frameshelf_ui::app_state::MessageKind::Error })
    );
    // Error message closes on confirm; library stays open.
    rt.click("dialog-message-ok");
    frame(&mut rt);
    assert!(rt.state.message.is_none());
    assert!(rt.state.has_library());
}

#[test]
fn corrupt_legacy_library_requires_confirmation_before_recreating() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("BrokenLegacy");
    let data_dir = folder.join(".frameshelf");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("library.json"), "{ broken").unwrap();

    let mut rt = runtime_with(AppState::default());
    rt.update(|s, _| s.open_library_async(folder.to_string_lossy().into_owned(), None));
    wait_until(&mut rt, "corruption reported", |s| s.message.is_some());

    // 未经确认：磁盘数据原样保留，资源库没有打开。
    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| m.kind == frameshelf_ui::app_state::MessageKind::Confirm)
    );
    assert!(!rt.state.has_library());
    assert_eq!(
        fs::read_to_string(data_dir.join("library.json")).unwrap(),
        "{ broken"
    );
    let discarded = || -> Vec<PathBuf> {
        fs::read_dir(&folder)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(".frameshelf.discarded-"))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(discarded().is_empty());

    rt.click("dialog-message-ok");
    wait_until(&mut rt, "library recreated after confirmation", |s| {
        s.has_library() && s.message.is_some()
    });

    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| m.kind == frameshelf_ui::app_state::MessageKind::Info)
    );
    let message = rt.state.message.as_ref().unwrap().message.clone();
    assert!(
        message.contains(".frameshelf.discarded-"),
        "message={message}"
    );
    assert_eq!(rt.state.library.display_name, "BrokenLegacy");
    assert!(folder.join(".frameshelf").join("library.json").is_file());
    // 旧数据保留为带时间戳的备份，没有被删除。
    let backups = discarded();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(
        fs::read_to_string(backups[0].join("library.json")).unwrap(),
        "{ broken"
    );
    assert!(!rt.state.is_busy());

    rt.click("dialog-message-ok");
    frame(&mut rt);
    assert!(rt.state.message.is_none());
}
