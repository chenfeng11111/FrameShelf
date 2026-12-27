//! 标签、评分与评分备注：标签选择器、标签筛选、文件夹定位。

mod common;
use common::*;

use std::sync::Arc;

use frameshelf_core::models::{MediaKind, MediaQuery, TagMatchMode};
use frameshelf_core::rules::natural_sort::PortableNaturalComparer;
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_core::traits::LibraryBackend;
use frameshelf_ui::app_state::FolderKey;
use frameshelf_ui::services::AppServices;
use frameshelf_ui::views::left::folder_node_key;
use rune::{Key, KeyEvent};

#[test]
fn rating_tag_picker_and_rating_note_flow() {
    let mut fx = Fixture::new("标签评分库");
    let a_id = fx.add_file("a.jpg", MediaKind::Image, b"a");
    let group = fx.store.create_tag_group("场景").unwrap();
    let tag = fx.store.create_tag("海边", Some(group.id)).unwrap();
    fx.store.add_tag_to_media(&[a_id], tag.id).unwrap();

    let settings_path = fx._temp.path().join("settings.json");
    let settings_service = Arc::new(AppSettingsService::new(&settings_path).unwrap());
    let mut state = fx.state();
    state.app_services = AppServices {
        settings_store: Some(settings_service.clone()),
        name_comparer: Arc::new(PortableNaturalComparer),
        factory: state.app_services.factory.clone(),
        playback_backend: None,
        window_activator: None,
        shell_actions: None,
        update_backend: None,
    };
    let mut rt = runtime_with(state);
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    wait_until(&mut rt, "tag chip", |s| {
        s.assigned_tags().iter().any(|(tag, _)| tag.name == "海边")
    });
    rt.frame(0.0);
    assert!(rt.find(&format!("tag-chip-{}", tag.id)).is_some());
    assert!(rt.find(&format!("tag-row-{}", tag.id)).is_some());
    assert!(rt.find(&format!("tag-section-{}", group.id)).is_some());

    // Scroll detail to the rating row (long details live in a scroll viewport).
    rt.update(|_, tx| tx.scroll_into_view("detail-rating"));
    frame(&mut rt);
    frame(&mut rt);
    // Rating star click persists and updates summary.
    rt.click("rating-star-3");
    frame(&mut rt);
    assert_eq!(rt.state.primary_rating(), 3);
    assert!(
        elem_text(&rt, "rating-summary")
            .unwrap_or_default()
            .contains("3 星")
    );
    wait_until(&mut rt, "rating persisted", |s| {
        s.services()
            .and_then(|svc| svc.backend.query_media(&MediaQuery::default()).ok())
            .and_then(|records| records.into_iter().find(|r| r.id == a_id))
            .is_some_and(|r| r.rating == 3)
    });
    // Clicking the same star clears rating.
    rt.click("rating-star-3");
    frame(&mut rt);
    assert_eq!(rt.state.primary_rating(), 0);

    // Rating note dialog saves normalized text into the current library.
    rt.click("rating-note-button");
    frame(&mut rt);
    assert!(rt.find("dialog-rating-note").is_some());
    rt.key(KeyEvent::from(Key::Text("  很棒的素材  ".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "rating note saved", |s| {
        s.dialog.is_none() && s.library.rating_note == "很棒的素材"
    });
    frame(&mut rt);
    assert_eq!(rt.state.library.rating_note, "很棒的素材");
    assert!(rt.find("dialog-rating-note").is_none());
    assert_eq!(
        rt.state
            .services()
            .and_then(|svc| svc.backend.get_rating_note().ok()),
        Some("很棒的素材".to_string())
    );

    // Remove tag from detail chip; add it back via the tag picker dialog.
    rt.click(&format!("tag-chip-remove-{}", tag.id));
    wait_until(&mut rt, "tag removed", |s| {
        s.item_by_id(a_id).is_some_and(|item| item.tags.is_empty())
    });
    rt.frame(0.0);
    rt.click("add-tags-button");
    frame(&mut rt);
    assert!(rt.find("dialog-tag-picker").is_some());
    rt.click(&format!("tag-picker-item-{}", tag.id));
    frame(&mut rt);
    assert!(rt.state
        .dialog
        .as_ref()
        .is_some_and(|d| matches!(d, frameshelf_ui::app_state::DialogState::TagPicker(p) if p.checked_new.contains(&tag.id))));
    rt.click("dialog-ok");
    wait_until(&mut rt, "tag added", |s| {
        s.item_by_id(a_id)
            .is_some_and(|item| item.tags.iter().any(|t| t.id == tag.id))
    });
    assert!(rt.find("dialog-tag-picker").is_none());

    // Tag filter dropdown: open the list, multi-select a tag, and switch AND/OR mode inside it.
    rt.click("browse-tag-filter");
    frame(&mut rt);
    assert!(rt.find("tag-filter-popup").is_some());
    rt.click(&format!("filter-tag-{}", tag.id));
    wait_until(&mut rt, "tag filter", |s| {
        s.browse.checked_tag_ids.contains_key(&tag.id) && s.browse.items.len() == 1
    });
    rt.frame(0.0);
    assert!(rt.find("tag-filter-popup").is_some());
    rt.click("browse-tag-match-any");
    wait_until(&mut rt, "tag match any", |s| {
        s.browse.tag_match == TagMatchMode::Any
    });
    rt.frame(0.0);
    rt.click("browse-tag-match-all");
    wait_until(&mut rt, "tag match all", |s| {
        s.browse.tag_match == TagMatchMode::All
    });
}

#[test]
fn reveal_folder_and_tag_picker_search_expansion_work() {
    let mut fx = Fixture::new("定位标签库");
    let nested_id = fx.add_file("旅行/2024/a.jpg", MediaKind::Image, b"a");
    let other_id = fx.add_file("其他/b.jpg", MediaKind::Image, b"b");
    let group = fx.store.create_tag_group("场景").unwrap();
    let seaside = fx.store.create_tag("海边", Some(group.id)).unwrap();
    let mountain = fx.store.create_tag("山顶", Some(group.id)).unwrap();
    let loose = fx.store.create_tag("待整理", None).unwrap();

    let mut rt = runtime_with(fx.state());
    rt.click(&format!("card-{nested_id}"));
    frame(&mut rt);
    assert_eq!(rt.state.browse.selection.primary, Some(nested_id));
    assert!(rt.find("reveal-folder-button").is_some());

    // Reveal in folder tree: selects the nested folder, filters to it and keeps media selected.
    rt.click("reveal-folder-button");
    wait_until(&mut rt, "revealed folder", |s| {
        s.folder_tree.selected == FolderKey::library("旅行\\2024")
            && !s.browse.is_loading
            && s.browse.items.len() == 1
            && s.browse.items[0].record.id == nested_id
    });
    rt.frame(0.0);
    assert!(rt.state.status_text().contains("已定位到文件夹"));
    assert!(
        rt.find(&folder_node_key(&FolderKey::library("旅行\\2024")))
            .is_some()
    );

    // Back to all media and open the tag picker.
    rt.click("folder-node-root");
    wait_until(&mut rt, "all media again", |s| s.browse.items.len() == 2);
    rt.update(|s, _| s.select_single(other_id));
    frame(&mut rt);
    rt.click("add-tags-button");
    frame(&mut rt);
    assert!(rt.find("dialog-tag-picker").is_some());
    assert!(
        rt.find(&format!("tag-picker-item-{}", seaside.id))
            .is_some()
    );
    assert!(
        rt.find(&format!("tag-picker-item-{}", mountain.id))
            .is_some()
    );
    assert!(rt.find(&format!("tag-picker-item-{}", loose.id)).is_some());

    // Typing into the search box filters tags and expands matching groups.
    rt.click("tag-picker-search");
    frame(&mut rt);
    rt.key(KeyEvent::from(Key::Text("山".to_string())));
    rt.frame(DT);
    assert!(
        rt.find(&format!("tag-picker-item-{}", mountain.id))
            .is_some()
    );
    assert!(
        rt.find(&format!("tag-picker-item-{}", seaside.id))
            .is_none()
    );
    assert!(rt.find(&format!("tag-picker-item-{}", loose.id)).is_none());
    assert!(
        rt.find(&format!("tag-picker-section-{}", group.id))
            .is_some()
    );

    // No-match search shows the empty hint.
    rt.key(KeyEvent::from(Key::Text("不存在".to_string())));
    rt.frame(DT);
    assert!(rt.find("tag-picker-empty").is_some());
    assert!(
        rt.find(&format!("tag-picker-item-{}", mountain.id))
            .is_none()
    );

    rt.click("dialog-cancel");
    frame(&mut rt);
    assert!(rt.find("dialog-tag-picker").is_none());
}
