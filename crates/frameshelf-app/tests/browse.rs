//! 浏览网格：文件夹筛选、搜索、排序、时长显示、缩放、滚动与键盘导航。

mod common;
use common::*;

use std::sync::Arc;

use frameshelf_core::models::{MediaKind, MediaMetadata};
use frameshelf_core::traits::LibraryBackend;
use frameshelf_ui::app_state::{AppState, FolderKey};
use frameshelf_ui::views::left::folder_node_key;
use rune::{Key, KeyEvent, Mods, Runtime};

#[test]
fn duration_sort_indexes_the_selected_folder_and_reorders_after_measuring() {
    let mut fx = Fixture::new("时长排序");
    fx.add_file("视频/z_short.mp4", MediaKind::Video, b"1");
    fx.add_file("视频/clip_mid.mp4", MediaKind::Video, b"22");
    fx.add_file("视频/other_long.mp4", MediaKind::Video, b"333");

    let mut rt = runtime_with(fx.state());

    // 汇总视图没有自己的文件夹：不会读取时长，只提示用户选择文件夹。
    rt.update(|s, _| {
        s.set_sort(frameshelf_core::models::MediaSortField::Duration, false);
    });
    wait_until(&mut rt, "aggregate duration hint", |s| {
        !s.browse.is_loading && s.status_text().contains("汇总视图")
    });
    assert!(rt.state.progress.metadata_index.scope.is_none());

    // 选中真实文件夹后，后台索引测量时长，完成时按完整时长重新排序一次。
    rt.update(|s, _| s.select_folder(FolderKey::library("视频")));
    wait_until(&mut rt, "duration indexed and reordered", |s| {
        let names: Vec<&str> = s
            .browse
            .items
            .iter()
            .map(|item| item.record.file_name.as_str())
            .collect();
        !s.browse.is_loading
            && names.as_slice() == ["z_short.mp4", "clip_mid.mp4", "other_long.mp4"]
    });
    assert!(rt.state.status_text().contains("已读取 3 个视频的时长"));
    assert!(rt.state.progress.metadata_index.text.is_empty());
}

#[test]
fn duration_sort_shows_video_duration_beside_file_size() {
    let mut fx = Fixture::new("时长显示");
    let clip_id = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let unmeasured_id = fx.add_file("unmeasured.mp4", MediaKind::Video, b"video2");
    let image_id = fx.add_file("image.jpg", MediaKind::Image, b"image");
    fx.store
        .save_metadata(
            clip_id,
            &MediaMetadata {
                duration_ms: Some(5_000),
                ..MediaMetadata::default()
            },
        )
        .unwrap();

    let mut rt = runtime_with(fx.state());
    frame(&mut rt);

    let clip_before = elem_text(&rt, &format!("card-meta-{clip_id}")).unwrap_or_default();
    assert!(
        clip_before.contains("5 B") && !clip_before.contains("00:05"),
        "duration must stay hidden unless sorting by duration: {clip_before:?}"
    );

    rt.update(|s, _| {
        s.set_sort(frameshelf_core::models::MediaSortField::Duration, false);
    });
    wait_until(&mut rt, "duration sort reload", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Duration
            && !s.browse.is_loading
    });
    frame(&mut rt);

    let clip_meta = elem_text(&rt, &format!("card-meta-{clip_id}")).unwrap_or_default();
    assert!(
        clip_meta.contains("5 B") && clip_meta.contains("00:05"),
        "duration-sorted video card should show size and duration: {clip_meta:?}"
    );
    let unmeasured_meta = elem_text(&rt, &format!("card-meta-{unmeasured_id}")).unwrap_or_default();
    assert!(
        unmeasured_meta.contains("6 B") && !unmeasured_meta.contains("00:0"),
        "video without duration metadata should only show size: {unmeasured_meta:?}"
    );
    let image_meta = elem_text(&rt, &format!("card-meta-{image_id}")).unwrap_or_default();
    assert!(
        !image_meta.contains("00:0"),
        "images should not show video duration: {image_meta:?}"
    );
}

#[test]
fn open_library_browse_folder_filter_search_sort_zoom_selection_and_thumbs() {
    let mut fx = Fixture::new("测试资源库");
    let a_id = fx.add_file("旅行/a.jpg", MediaKind::Image, b"aaa");
    let b_id = fx.add_file("旅行/b.jpg", MediaKind::Image, b"bbbb");
    let clip_id = fx.add_file("视频/clip.mp4", MediaKind::Video, b"clip-data");
    let group = fx.store.create_tag_group("地点").unwrap();
    let tag = fx.store.create_tag("旅行", Some(group.id)).unwrap();
    fx.store.add_tag_to_media(&[b_id], tag.id).unwrap();
    fx.store.add_tag_to_media(&[clip_id], tag.id).unwrap();

    let mut rt = runtime_with(fx.state());
    assert_eq!(rt.state.library.window_title(), "FrameShelf");
    rt.frame(0.0);
    assert_eq!(rt.window_title(), Some("FrameShelf"));
    assert_eq!(rt.state.browse.items.len(), 3);
    assert_eq!(rt.state.folder_tree.roots.len(), 2);
    assert_eq!(elem_text(&rt, "app-title").as_deref(), Some("测试资源库"));
    assert!(
        elem_text(&rt, "browse-result-count")
            .unwrap_or_default()
            .contains("3 项媒体")
    );

    let search_width = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("search-input"))
        .map(|e| e.rect[2])
        .expect("search-input exists");
    assert!(
        search_width >= 180.0,
        "search input must not collapse in the toolbar at 1280px: width={search_width}"
    );

    // Thumbnails load asynchronously for visible cards; all three cards mount.
    wait_until(&mut rt, "thumbnails", |s| !s.thumbs.is_empty());
    assert!(rt.find(&format!("card-{a_id}")).is_some());
    assert!(rt.find(&format!("card-{clip_id}")).is_some());
    assert!(rt.find(&format!("thumb-{a_id}")).is_some());

    // Folder tree click filters to that folder (direct children only).
    let travel_key = folder_node_key(&FolderKey::library("旅行"));
    assert!(
        rt.find(&travel_key).is_some(),
        "travel node key {travel_key}"
    );
    rt.click(&travel_key);
    wait_until(&mut rt, "folder filter", |s| {
        s.browse.items.len() == 2 && s.folder_tree.selected == FolderKey::library("旅行")
    });
    assert!(rt.find(&format!("card-{a_id}")).is_some());
    assert!(rt.find(&format!("card-{b_id}")).is_some());
    assert!(rt.find(&format!("card-{clip_id}")).is_none());
    assert!(
        elem_text(&rt, "browse-result-count")
            .unwrap_or_default()
            .contains("2 项媒体")
    );

    // Back to all media.
    rt.click("folder-node-root");
    wait_until(&mut rt, "all media", |s| s.browse.items.len() == 3);

    // Search through the real TextInput (ASCII, Enter submits).
    rt.click("search-input");
    frame(&mut rt);
    rt.key(KeyEvent::from(Key::Text("clip".to_string())));
    rt.frame(DT);
    rt.key(KeyEvent::from(Key::Enter));
    wait_until(&mut rt, "search result", |s| {
        s.browse.items.len() == 1 && s.browse.items[0].record.id == clip_id
    });
    rt.click("browse-clear-filters");
    wait_until(&mut rt, "clear filters", |s| s.browse.items.len() == 3);

    // Sort popup: field list and ascending/descending are selected in separate sections.
    rt.click("browse-sort");
    frame(&mut rt);
    assert!(rt.find("sort-popup").is_some());
    rt.click("sort-field-size");
    wait_until(&mut rt, "sort size field", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Size
    });
    frame(&mut rt);
    assert!(rt.find("sort-popup").is_some());
    rt.click("sort-direction-desc");
    wait_until(&mut rt, "sort size descending", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Size
            && s.browse.sort_descending
    });
    rt.frame(0.0);
    key(&mut rt, Key::Escape);
    assert!(rt.find("sort-popup").is_none());
    assert!(rt.find("browse-sort-dir").is_none());

    // Zoom updates items per row and persists into settings.
    rt.update(|s, tx| s.set_items_per_row_anchored(3, tx));
    rt.frame(0.0);
    assert_eq!(rt.state.browse.items_per_row, 3);
    assert_eq!(rt.state.settings.items_per_row, 3);

    // Click card selects, keyboard arrow moves selection, Ctrl+A selects all.
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    assert_eq!(rt.state.browse.selection.primary, Some(a_id));
    rt.update(|_, tx| tx.focus("pane-center", true));
    rt.frame(0.0);
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert_eq!(rt.state.browse.selection.selected_count(), 3);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.browse.selection.selected_count(), 0);

    // Select the video: metadata extraction fills detail fields.
    rt.update(|s, _| s.select_single(clip_id));
    frame(&mut rt);
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip_id)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    rt.frame(0.0);
    let resolution = elem_text(&rt, "detail-field-宽 / 高").unwrap_or_default();
    assert!(resolution.contains("1280"), "resolution={resolution:?}");
    let duration = elem_text(&rt, "detail-field-时长").unwrap_or_default();
    assert!(duration.contains("00:05"), "duration={duration:?}");
    assert!(rt.find("detail-media-info").is_some());
    assert!(rt.find("play-toggle").is_some());
    assert!(rt.find("rating-note-button").is_some());
}

#[test]
fn cards_scale_to_fill_grid_based_on_columns_and_aspect_ratio() {
    let mut fx = Fixture::new("fill-card-size");
    let short_id = fx.add_file("short.jpg", MediaKind::Image, b"a");
    let long_name = format!("A{}.jpg", "x".repeat(120));
    let long_id = fx.add_file(&long_name, MediaKind::Image, b"bb");
    let mut rt = runtime_with(fx.state());
    frame(&mut rt);

    let metrics = rt.state.grid_metrics();
    let grid_width = rt.state.grid_available_width();
    let cols = rt.state.grid_columns() as f32;
    assert_eq!(cols as usize, rt.state.browse.items_per_row);
    assert!(
        (cols * metrics.card_width + frameshelf_ui::layout::GRID_GAP * (cols - 1.0) - grid_width)
            .abs()
            < 0.75,
        "cards and inter-column gaps must span the grid width"
    );
    let expected_w = metrics.card_width;
    let expected_h = (expected_w * frameshelf_ui::layout::CARD_THUMB_RATIO).round()
        + frameshelf_ui::layout::CARD_TEXT_H;
    assert!((metrics.card_height - expected_h).abs() < 0.01);

    let short = rt
        .presented(&format!("card-{short_id}"))
        .expect("short card")
        .0;
    let long = rt
        .presented(&format!("card-{long_id}"))
        .expect("long card")
        .0;
    assert!(
        (short[2] - expected_w).abs() < 0.5,
        "short card width {} != {expected_w}",
        short[2]
    );
    assert!(
        (long[2] - expected_w).abs() < 0.5,
        "long file name must not widen card: {} != {expected_w}",
        long[2]
    );
    assert!((short[2] - long[2]).abs() < 0.5);
    assert!(
        (short[3] - expected_h).abs() < 0.5,
        "card height {} != {expected_h}",
        short[3]
    );

    // Resizing the window keeps the column count and stretches cards to fill it.
    let narrow_w = expected_w;
    rt.set_viewport((1600.0, 900.0), 1.0);
    for _ in 0..8 {
        rt.frame(DT);
    }
    let expected_w = rt.state.grid_metrics().card_width;
    assert!(
        expected_w > narrow_w,
        "card width should grow with the wider window: {narrow_w} -> {expected_w}"
    );
    let short = rt
        .presented(&format!("card-{short_id}"))
        .expect("short card after resize")
        .0;
    assert!(
        (short[2] - expected_w).abs() < 0.5,
        "card width must fill the resized grid: {} != {expected_w}",
        short[2]
    );
    let expected_h = (expected_w * frameshelf_ui::layout::CARD_THUMB_RATIO).round()
        + frameshelf_ui::layout::CARD_TEXT_H;
    assert!(
        (short[3] - expected_h).abs() < 0.5,
        "card height must follow the fixed aspect ratio: {} != {expected_h}",
        short[3]
    );

    // Ctrl+wheel down increases columns (max 10); Ctrl+wheel up decreases them (min 2).
    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    let wheel = |rt: &mut Runtime<AppState>, dy: f32| {
        rt.wheel_event(
            rune::WheelEvent::new(0.0, dy)
                .at(x, y)
                .mods(Mods::CTRL)
                .phase(rune::GesturePhase::Moved)
                .notch(true)
                .ticks(Some(dy.signum())),
        );
        rt.frame(DT);
    };
    let before_cols = rt.state.browse.items_per_row;
    let before_width = rt.state.grid_metrics().card_width;
    wheel(&mut rt, -120.0);
    assert!(
        rt.state.browse.items_per_row > before_cols,
        "wheel down must increase items per row: {before_cols} -> {}",
        rt.state.browse.items_per_row
    );
    let after_width = rt.state.grid_metrics().card_width;
    assert!(
        after_width < before_width,
        "more columns must shrink cards to keep filling the width: {before_width} -> {after_width}"
    );
    for _ in 0..12 {
        wheel(&mut rt, -120.0);
    }
    assert_eq!(rt.state.browse.items_per_row, 10);
    let ten_col_width = rt.state.grid_metrics().card_width;
    assert_eq!(rt.state.grid_columns(), 10);
    let grid_width = rt.state.grid_available_width();
    assert!(
        (10.0 * ten_col_width + frameshelf_ui::layout::GRID_GAP * 9.0 - grid_width).abs() < 0.75,
        "ten columns must still span the grid width"
    );
    for _ in 0..12 {
        wheel(&mut rt, 120.0);
    }
    assert_eq!(rt.state.browse.items_per_row, 2);
    let two_col_width = rt.state.grid_metrics().card_width;
    assert_eq!(rt.state.grid_columns(), 2);
    assert!(
        two_col_width > ten_col_width,
        "fewer columns must enlarge cards: {ten_col_width} -> {two_col_width}"
    );
    let grid_width = rt.state.grid_available_width();
    assert!(
        (2.0 * two_col_width + frameshelf_ui::layout::GRID_GAP - grid_width).abs() < 0.75,
        "two columns must still span the grid width"
    );
}

#[test]
fn scrolling_loads_thumbnails_for_newly_visible_cards() {
    let mut fx = Fixture::new("滚动加载可见封面");
    for index in 0..200 {
        fx.add_file(&format!("img{index:03}.jpg"), MediaKind::Image, b"x");
    }
    let mut rt = runtime_with(fx.state());
    rt.frame(DT);

    let top_visible = rt.state.browse.visible_rows.clone();
    assert!(!top_visible.is_empty(), "initial visible range must exist");
    // 只为真正可见的卡片请求封面，而不是按列数把范围放大到整页之后。
    wait_until(&mut rt, "top thumbnails", |s| {
        let range = s.browse.visible_rows.clone();
        let end = range.end.min(s.browse.items.len());
        range.start < end
            && s.browse.items[range.start..end]
                .iter()
                .all(|item| s.thumbs.get(item.record.id).is_some())
    });
    assert!(
        rt.state.thumbs.len() <= top_visible.len(),
        "only visible cards should be requested, loaded={} visible={}",
        rt.state.thumbs.len(),
        top_visible.len()
    );

    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-100.0)),
    );
    rt.frame(DT);
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.y.get() > 0.0,
        "grid should have scrolled down"
    );

    wait_until(&mut rt, "scrolled thumbnails", |s| {
        let range = s.browse.visible_rows.clone();
        let end = range.end.min(s.browse.items.len());
        range.start > 0
            && range.start < end
            && s.browse.items[range.start..end]
                .iter()
                .all(|item| s.thumbs.get(item.record.id).is_some())
    });
}

#[test]
fn reordering_grid_keeps_scroll_offset() {
    let mut fx = Fixture::new("排序保持滚动");
    for index in 0..60 {
        let size = if index % 2 == 0 {
            vec![b'x'; 1]
        } else {
            vec![b'x'; (60 - index) as usize]
        };
        fx.add_file(&format!("img{index:02}.jpg"), MediaKind::Image, &size);
    }
    let mut rt = runtime_with(fx.state());
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.max_y.get() > 0.0,
        "grid must be scrollable with 60 items"
    );

    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-4.0)),
    );
    rt.frame(DT);
    rt.frame(DT);
    let before_y = rt.state.scroll_probe.y.get();
    assert!(before_y > 0.0, "grid should have scrolled down");

    // Select the first visible card (the runtime's implicit scroll anchor before sorting).
    let first_visible_index = 4 * rt.state.grid_columns();
    let selected_id = rt.state.browse.items[first_visible_index].record.id;
    let before_order: Vec<i64> = rt
        .state
        .browse
        .items
        .iter()
        .map(|item| item.record.id)
        .collect();
    rt.update(|s, _tx| s.select_single(selected_id));
    rt.frame(DT);

    rt.update(|s, _tx| s.set_sort(frameshelf_core::models::MediaSortField::Size, true));
    wait_until(&mut rt, "sort size descending", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Size
            && s.browse.sort_descending
            && !s.browse.is_loading
    });
    for _ in 0..4 {
        rt.frame(DT);
    }
    let after_order: Vec<i64> = rt
        .state
        .browse
        .items
        .iter()
        .map(|item| item.record.id)
        .collect();
    assert_ne!(
        before_order, after_order,
        "sorting should reorder the grid items"
    );
    assert_eq!(rt.state.browse.selection.primary, Some(selected_id));
    let after_y = rt.state.scroll_probe.y.get();
    assert!(
        (after_y - before_y).abs() <= 1.0,
        "reordering must keep the scrollbar position: {before_y} -> {after_y}"
    );

    rt.update(|s, _tx| s.set_sort_descending(false));
    wait_until(&mut rt, "sort size ascending", |s| {
        !s.browse.sort_descending && !s.browse.is_loading
    });
    for _ in 0..4 {
        rt.frame(DT);
    }
    let final_y = rt.state.scroll_probe.y.get();
    assert!(
        (final_y - before_y).abs() <= 1.0,
        "reversing sort must keep the scrollbar position: {before_y} -> {final_y}"
    );
}

#[test]
fn switching_folder_returns_browse_scroll_to_top() {
    let mut fx = Fixture::new("切换文件夹回到顶部");
    for index in 0..60 {
        fx.add_file(&format!("A/img{index:02}.jpg"), MediaKind::Image, b"x");
    }
    fx.add_file("B/only.jpg", MediaKind::Image, b"x");
    let mut rt = runtime_with(fx.state());
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.max_y.get() > 0.0,
        "grid must be scrollable with 60 items"
    );

    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-4.0)),
    );
    rt.frame(DT);
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.y.get() > 0.0,
        "grid should have scrolled down before switching folders"
    );

    rt.update(|s, _| s.select_folder(FolderKey::library("B")));
    wait_until(&mut rt, "folder B items", |s| {
        !s.browse.is_loading && s.browse.items.len() == 1
    });
    for _ in 0..4 {
        rt.frame(DT);
    }
    assert_eq!(
        rt.state.scroll_probe.y.get(),
        0.0,
        "switching folder must reset the scroll probe to the top"
    );
    assert_eq!(
        rt.scroll_offset_f64("browse-grid-scroll"),
        Some((0.0, 0.0)),
        "switching folder must reset the grid scroll offset to the top"
    );
}

#[test]
fn plain_wheel_scrolls_one_row_per_notch_and_accumulates_precise_deltas() {
    let mut fx = Fixture::new("滚轮");
    for index in 0..60 {
        fx.add_file(&format!("img{index:02}.jpg"), MediaKind::Image, b"x");
    }
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(backend));
    rt.frame(DT);
    let max_y = rt.state.scroll_probe.max_y.get();
    assert!(max_y > 0.0, "grid must be scrollable with 60 items");
    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    let pitch = frameshelf_ui::layout::card_metrics(
        rt.state.layout_probe.center_width.get(),
        rt.state.browse.items_per_row,
    )
    .row_pitch;
    assert_eq!(rt.state.scroll_probe.y.get(), 0.0);

    // One wheel notch (negative ticks = content moves up/view later) scrolls one row.
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-1.0)),
    );
    rt.frame(DT);
    let after_notch = rt.state.scroll_probe.y.get();
    assert!(
        (after_notch - f64::from(pitch)).abs() <= 2.0,
        "expected one row ({pitch}), got {after_notch}"
    );

    // Precise trackpad deltas accumulate until a whole row is reached.
    let half = -pitch / 2.0 - 1.0;
    rt.wheel_event(
        rune::WheelEvent::new(0.0, half)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .precise(true),
    );
    rt.frame(DT);
    assert!(
        (rt.state.scroll_probe.y.get() - after_notch).abs() <= 2.0,
        "partial precise delta must not scroll yet"
    );
    rt.wheel_event(
        rune::WheelEvent::new(0.0, half)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .precise(true),
    );
    rt.frame(DT);
    let after_precise = rt.state.scroll_probe.y.get();
    assert!(
        (after_precise - (after_notch + f64::from(pitch))).abs() <= 2.0,
        "accumulated precise deltas should move one row: {after_notch} -> {after_precise}"
    );
}

#[test]
fn arrow_navigation_scrolls_grid_only_when_selection_leaves_viewport() {
    let mut fx = Fixture::new("键盘滚动");
    for index in 0..60 {
        fx.add_file(&format!("img{index:02}.jpg"), MediaKind::Image, b"x");
    }
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(backend));
    rt.frame(DT);
    rt.update(|_, tx| tx.focus("pane-center", true));
    rt.frame(DT);

    let press = |rt: &mut Runtime<AppState>, key: Key| {
        rt.key(KeyEvent::from(key));
        rt.frame(DT);
    };

    let cols = rt.state.grid_columns();
    let metrics = rt.state.grid_metrics();
    let viewport_h = rt.state.scroll_probe.viewport_h.get();
    assert!(viewport_h > 0.0, "grid viewport height must be known");
    assert!(rt.state.scroll_probe.max_y.get() > 0.0);

    // 第一行可见，方向键在可见区域内移动时不应改变滚动位置。
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll_probe.y.get(), 0.0);
    if metrics.card_height + metrics.row_pitch <= viewport_h {
        press(&mut rt, Key::Down);
        assert_eq!(
            rt.state.scroll_probe.y.get(),
            0.0,
            "moving to an already visible row must not scroll"
        );
    }

    // End 跳到末尾：应只滚动到末行刚好进入窗口底部，而不是把末行顶到窗口最上方。
    press(&mut rt, Key::End);
    let y = rt.state.scroll_probe.y.get() as f32;
    let last_row = (rt.state.browse.items.len() - 1) / cols;
    let last_top = last_row as f32 * metrics.row_pitch;
    let last_bottom = last_top + metrics.card_height;
    assert!(y > 0.0);
    assert!(
        (y + viewport_h - last_bottom).abs() <= 2.0,
        "last row should align with viewport bottom: y={y}, viewport={viewport_h}, bottom={last_bottom}"
    );
    assert!(
        last_top >= y - 0.5,
        "last row top {last_top} should remain visible below scroll offset {y}"
    );

    // Home 回到开头，再把首行滚动回窗口顶部。
    press(&mut rt, Key::Home);
    assert_eq!(rt.state.scroll_probe.y.get(), 0.0);
}
