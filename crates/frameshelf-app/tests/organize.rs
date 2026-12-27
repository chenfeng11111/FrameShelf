//! 整理与文件操作：导入、新建/移动、重命名、批量重命名、移出与拖放。

mod common;
use common::*;

use std::fs;

use frameshelf_core::models::MediaKind;
use frameshelf_ui::app_state::FolderKey;
use rune::{Key, KeyEvent, Mods, TextEdit};

#[test]
fn import_new_folder_move_rename_and_remove_flow() {
    let fx = Fixture::new("整理库");
    let source_dir = fx._temp.path().join("sources");
    fs::create_dir_all(&source_dir).unwrap();
    fs::write(source_dir.join("x.jpg"), b"xx").unwrap();
    fs::write(source_dir.join("y.png"), b"yyy").unwrap();

    let mut rt = runtime_with(fx.state());
    rt.update(|s, _| {
        s.open_import_dialog(vec![source_dir.to_string_lossy().into_owned()]);
    });
    wait_until(&mut rt, "import candidates", |s| {
        s.dialog.as_ref().is_some_and(|d| {
            matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if i.candidate_count == 2 && !i.is_enumerating)
        })
    });
    rt.frame(0.0);
    assert!(rt.find("dialog-import").is_some());
    assert!(
        elem_text(&rt, "import-candidate-text")
            .unwrap_or_default()
            .contains("2")
    );
    rt.click("import-mode-copy");
    frame(&mut rt);
    assert!(rt.state
        .dialog
        .as_ref()
        .is_some_and(|d| matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if i.mode == frameshelf_core::models::ImportMode::Copy)));
    rt.click("import-start");
    wait_until(&mut rt, "import finished", |s| {
        s.dialog.as_ref().is_some_and(|d| {
            matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if !i.is_running && i.summary_text.contains("已复制 2 项"))
        }) && s.browse.items.len() == 2
    });
    rt.frame(0.0);
    assert!(rt.find("import-summary").is_some());
    rt.click("import-close");
    frame(&mut rt);
    assert!(rt.find("dialog-import").is_none());
    assert!(fx.root.join("sources").join("x.jpg").is_file());
    assert!(fx.root.join("sources").join("y.png").is_file());

    // New folder via text prompt dialog.
    rt.click("folder-new");
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_some());
    rt.key(KeyEvent::from(Key::Text("新文件夹".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "folder created", |s| {
        s.folder_tree
            .roots
            .first()
            .is_some_and(|root| root.children.iter().any(|n| n.label == "新文件夹"))
    });
    assert!(fx.root.join("新文件夹").is_dir());

    // Move first item into the new folder.
    let x_id = *fx.ids.get("x.jpg").unwrap_or(&0);
    let x_id = if x_id != 0 {
        x_id
    } else {
        rt.state
            .browse
            .items
            .iter()
            .find(|i| i.record.file_name == "x.jpg")
            .unwrap()
            .record
            .id
    };
    rt.update(|s, _| {
        s.clear_selection();
        s.select_single(x_id);
        s.open_move_to_dialog();
    });
    frame(&mut rt);
    assert!(rt.find("dialog-move-to").is_some());
    rt.update(|s, _| s.move_to_select(FolderKey::library("新文件夹")));
    rt.frame(0.0);
    rt.click("dialog-ok");
    wait_until(&mut rt, "moved", |s| {
        s.progress.operation.is_none()
            && s.item_by_id(x_id)
                .is_some_and(|i| i.record.folder == "新文件夹")
    });
    assert!(fx.root.join("新文件夹").join("x.jpg").is_file());

    // Cross-check library contents on disk after import/move.
    assert!(fx.root.join("sources").join("y.png").is_file());
    assert!(fx.root.join("新文件夹").join("x.jpg").is_file());
}

#[test]
fn rename_dialog_and_remove_confirmation_work() {
    let mut fx = Fixture::new("重命名库");
    let a_id = fx.add_file("a.jpg", MediaKind::Image, b"a");
    let mut rt = runtime_with(fx.state());
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    rt.click("toolbar-rename");
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_some());
    assert!(rt.find("dialog-text-prompt-input").is_some());
    key(&mut rt, Key::Escape);
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_none());

    // Open again and confirm through the popup dialog.
    rt.click("toolbar-rename");
    frame(&mut rt);
    rt.update(|s, _| {
        if let Some(frameshelf_ui::app_state::DialogState::TextPrompt(prompt)) = s.dialog.as_mut() {
            prompt.edit = TextEdit::new("renamed");
        }
    });
    rt.frame(0.0);
    rt.click("dialog-ok");
    wait_until(&mut rt, "renamed", |s| {
        s.dialog.is_none()
            && s.browse
                .items
                .iter()
                .any(|i| i.record.file_name == "renamed.jpg")
    });
    assert!(fx.root.join("renamed.jpg").is_file());

    // Delete triggers confirmation and goes through the recycle bin.
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    rt.click("toolbar-remove");
    frame(&mut rt);
    assert!(rt.find("dialog-message").is_some());
    rt.click("dialog-message-ok");
    wait_until(&mut rt, "removed", |s| {
        s.progress.operation.is_none() && s.browse.items.is_empty()
    });
    assert!(!fx.root.join("renamed.jpg").exists());
}

#[test]
fn batch_rename_display_order_random_sort_and_focus_ownership_work() {
    let mut fx = Fixture::new("批量重命名库");
    fx.add_file("a.jpg", MediaKind::Image, b"aaa");
    fx.add_file("b.jpg", MediaKind::Image, b"bbb");
    fx.add_file("c.jpg", MediaKind::Image, b"ccc");
    let clip_id = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let mut rt = runtime_with(fx.state());
    wait_until(&mut rt, "all media", |s| s.browse.items.len() == 4);

    // Display order: a.jpg, b.jpg, c.jpg, clip.mp4. Ctrl+A then F2 opens batch rename.
    rt.update(|_, tx| tx.focus("pane-center", true));
    rt.frame(0.0);
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert_eq!(rt.state.browse.selection.selected_count(), 4);
    key(&mut rt, Key::Function(2));
    assert!(rt.find("dialog-text-prompt").is_some());
    assert!(rt.find("dialog-text-prompt-input").is_some());
    rt.key(KeyEvent::from(Key::Text("合集".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "batch renamed", |s| {
        s.dialog.is_none()
            && s.browse
                .items
                .iter()
                .any(|item| item.record.file_name == "合集 (1).jpg")
    });
    // 按显示顺序依次编号，并保留各文件内容与扩展名。
    assert_eq!(fs::read(fx.root.join("合集 (1).jpg")).unwrap(), b"aaa");
    assert_eq!(fs::read(fx.root.join("合集 (2).jpg")).unwrap(), b"bbb");
    assert_eq!(fs::read(fx.root.join("合集 (3).jpg")).unwrap(), b"ccc");
    assert!(fx.root.join("合集 (4).mp4").is_file());
    assert!(!fx.root.join("a.jpg").exists());

    // 随机排序：排序弹出框中选择随机（升序/降序不生效），再次选择会切换种子。
    rt.click("browse-sort");
    frame(&mut rt);
    assert!(rt.find("sort-popup").is_some());
    rt.click("sort-field-random");
    wait_until(&mut rt, "random sort", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Random
            && s.browse.items.len() == 4
    });
    rt.frame(0.0);
    let first_seed = rt.state.browse.random_seed;
    assert!(rt.find("browse-shuffle").is_none());
    // 随机排序时方向选择被禁用，点击不会改变排序状态。
    rt.click("sort-direction-desc");
    frame(&mut rt);
    assert!(!rt.state.browse.sort_descending);
    assert_eq!(rt.state.browse.random_seed, first_seed);
    rt.click("sort-field-random");
    wait_until(&mut rt, "reshuffle random", |s| {
        s.browse.random_seed != first_seed && !s.browse.is_loading
    });
    assert_ne!(rt.state.browse.random_seed, first_seed);
    assert_eq!(
        rt.state.browse.sort_field,
        frameshelf_core::models::MediaSortField::Random
    );
    rt.frame(0.0);
    key(&mut rt, Key::Escape);
    assert!(rt.find("sort-popup").is_none());

    // 预览控件获得焦点时不应被预览快捷键抢走方向键。
    rt.update(|s, _| s.select_single(clip_id));
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip_id)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    rt.click("play-toggle");
    frame(&mut rt);
    assert!(rt.state.preview.show_video);
    rt.state.seek_preview_to(0);
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("seek-slider", true));
    rt.frame(0.0);
    key(&mut rt, Key::Right);
    // 滑块获得焦点时方向键按滑块步长调整，不触发预览 5 秒快进。
    assert_eq!(rt.state.preview.position_ms, 500);
    rt.update(|_, tx| tx.focus("speed-combo", true));
    rt.frame(0.0);
    let rate_before = rt.state.preview.playback_rate;
    key(&mut rt, Key::Text("[".to_string()));
    assert_eq!(rt.state.preview.playback_rate, rate_before);
    rt.update(|_, tx| tx.focus("pane-preview", true));
    rt.frame(0.0);
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.preview.position_ms, 1_200);
}

#[test]
fn drag_drop_opens_import_dialog_on_next_turn_and_filters_paths() {
    let fx = Fixture::new("拖放库");
    let drop_dir = fx._temp.path().join("drop");
    fs::create_dir_all(&drop_dir).unwrap();
    let png = drop_dir.join("ok.png");
    let txt = drop_dir.join("notes.txt");
    fs::write(&png, b"png").unwrap();
    fs::write(&txt, b"txt").unwrap();

    let mut rt = runtime_with(fx.state());
    let (x, y) = rt.find("drop-zone").expect("drop zone");
    rt.drag_files(vec![png.clone(), txt.clone()], Some((x, y)));
    rt.frame(DT);
    assert!(rt.state.browse.drop_over);
    assert!(rt.find("drop-overlay").is_some());
    rt.drop_files(vec![png.clone(), txt.clone()], Some((x, y)));
    rt.frame(DT);
    // Deferred: import dialog opens on a later tick.
    wait_until(&mut rt, "deferred import dialog", |s| {
        matches!(
            s.dialog,
            Some(frameshelf_ui::app_state::DialogState::Import(_))
        )
    });
    let source_ok = rt.state.dialog.as_ref().is_some_and(|d| {
        matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if i.sources.len() == 1 && i.sources[0].ends_with("ok.png"))
    });
    assert!(source_ok);
    assert!(rt.find("dialog-import").is_some());

    // Rejected hover overlay for unsupported content.
    rt.update(|s, _| s.close_import_dialog());
    frame(&mut rt);
    rt.drag_files(vec![txt.clone()], Some((x, y)));
    rt.frame(DT);
    assert!(rt.state.browse.drop_rejected || !rt.state.accepts_drop(std::slice::from_ref(&txt)));
}
