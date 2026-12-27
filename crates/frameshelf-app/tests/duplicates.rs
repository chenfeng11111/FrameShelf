//! 查重窗口：分组、手动合并、保留项、容差重算与缩略图隔离。

mod common;
use common::*;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use frameshelf_core::models::{
    DuplicateCandidate, DuplicateGroupVisualKind, DuplicateScanResult, MediaKind,
    MediaLocationKind, MediaRecord,
};
use frameshelf_ui::app_state::{DuplicateWindowState, FolderKey};

#[test]
fn duplicate_window_grouping_manual_merge_keep_and_close() {
    let mut fx = Fixture::new("查重库");
    let a_id = fx.add_file("视频/dupA.mp4", MediaKind::Video, b"a");
    let b_id = fx.add_file("视频/dupB.mp4", MediaKind::Video, b"b");
    let other_id = fx.add_file("视频/other.mp4", MediaKind::Video, b"c");
    let mut state = fx.state();
    state.settings.duplicate_tolerance_ms = 1000;
    let mut rt = runtime_with(state);

    rt.update(|s, _| s.select_folder(FolderKey::library("视频")));
    wait_until(&mut rt, "video folder items", |s| s.browse.items.len() == 3);
    rt.click("toolbar-duplicates");
    frame(&mut rt);
    assert_eq!(rt.shared_window_keys(), vec!["duplicates"]);
    wait_until(&mut rt, "duplicate scan", |s| {
        s.duplicate
            .as_ref()
            .is_some_and(|d| !d.is_scanning && d.result.is_some())
    });
    let group_info = {
        let dup = rt.state.duplicate.as_ref().unwrap();
        (
            dup.groups.len(),
            dup.groups[0].group.items.len(),
            dup.groups[0]
                .group
                .items
                .iter()
                .map(|i| i.record.id)
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(group_info.0, 1, "one duration group");
    assert_eq!(group_info.1, 2, "two grouped videos");
    assert!(group_info.2.contains(&a_id) && group_info.2.contains(&b_id));
    assert!(!group_info.2.contains(&other_id));

    // Shared window renders rows and toggles row selection/preview.
    let (has_row, has_picture_tolerance, title) = rt
        .with_window("duplicates", |w| {
            w.frame(0.0);
            (
                w.find(&format!("dup-row-{a_id}")).is_some(),
                w.find("dup-picture-tolerance-combo").is_some(),
                w.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("dup-title"))
                    .and_then(|e| e.text)
                    .unwrap_or_default(),
            )
        })
        .unwrap();
    assert!(has_row);
    assert!(has_picture_tolerance);
    assert!(title.contains("视频"));

    rt.with_window("duplicates", |w| {
        w.click(&format!("dup-row-{a_id}"));
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    assert_eq!(
        rt.state.duplicate.as_ref().and_then(|d| d.current_item),
        Some(a_id)
    );

    // Check/uncheck defaults: suggested keep not checked, other duplicate checked.
    let dup = rt.state.duplicate.as_ref().unwrap();
    let group = &dup.groups[0].group;
    let keep_id = group
        .items
        .iter()
        .find(|i| i.is_suggested_keep)
        .unwrap()
        .record
        .id;
    let other_dup_id = if keep_id == a_id { b_id } else { a_id };
    assert!(!dup.checked_for(
        group,
        group.items.iter().find(|i| i.record.id == keep_id).unwrap()
    ));
    assert!(
        dup.checked_for(
            group,
            group
                .items
                .iter()
                .find(|i| i.record.id == other_dup_id)
                .unwrap()
        )
    );

    // Flip checkbox through the UI.
    rt.with_window("duplicates", |w| {
        w.click(&format!("dup-check-{other_dup_id}"));
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    assert_eq!(
        rt.state.duplicate.as_ref().unwrap().checked_ids(),
        Vec::<i64>::new()
    );

    // Manual group: select both rows (Ctrl-like state call) and click merge.
    rt.update(|s, _| {
        let dup = s.duplicate.as_mut().unwrap();
        dup.selected_ids.clear();
        dup.selected_ids.insert(a_id);
        dup.selected_ids.insert(b_id);
    });
    rt.with_window("duplicates", |w| {
        w.frame(0.0);
        w.click("dup-merge");
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    let dup = rt.state.duplicate.as_ref().unwrap();
    assert_eq!(dup.groups.len(), 1);
    assert_eq!(
        dup.groups[0].group.visual_kind,
        DuplicateGroupVisualKind::Manual
    );
    assert!(dup.manual.group_for(a_id).is_some());

    // Set current b as keep and verify keep switches.
    rt.update(|s, _| {
        if let Some(dup) = s.duplicate.as_mut() {
            dup.current_item = Some(b_id);
            dup.selected_ids.clear();
            dup.selected_ids.insert(b_id);
        }
    });
    rt.with_window("duplicates", |w| {
        w.frame(0.0);
        w.click("dup-set-keep");
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    let dup = rt.state.duplicate.as_ref().unwrap();
    let keep = dup.groups[0]
        .group
        .items
        .iter()
        .find(|i| i.is_suggested_keep)
        .unwrap()
        .record
        .id;
    assert_eq!(keep, b_id);
    assert!(
        dup.checked_for(
            &dup.groups[0].group,
            dup.groups[0]
                .group
                .items
                .iter()
                .find(|i| i.record.id == a_id)
                .unwrap()
        )
    );
    assert!(
        !dup.checked_for(
            &dup.groups[0].group,
            dup.groups[0]
                .group
                .items
                .iter()
                .find(|i| i.record.id == b_id)
                .unwrap()
        )
    );

    // Changing tolerance regroups from cached candidates without rescanning.
    let scans_before = rt.state.duplicate_counters.scans_started;
    rt.update(|s, _| s.duplicate_change_tolerance(0));
    rt.frame(DT);
    assert_eq!(rt.state.duplicate_counters.scans_started, scans_before);
    assert_eq!(rt.state.settings.duplicate_tolerance_ms, 0);
    assert_eq!(rt.state.duplicate.as_ref().unwrap().manual.len(), 1);

    // Changing picture similarity tolerance also regroups from cached hashes only.
    rt.update(|s, _| s.duplicate_change_picture_tolerance(95));
    rt.frame(DT);
    assert_eq!(rt.state.duplicate_counters.scans_started, scans_before);
    assert_eq!(rt.state.settings.duplicate_picture_tolerance_percent, 95);
    let dup = rt.state.duplicate.as_ref().unwrap();
    assert_eq!(dup.picture_tolerance_percent, 95);
    assert_eq!(dup.result.as_ref().unwrap().picture_tolerance_percent, 95);
    assert_eq!(dup.manual.len(), 1);

    // Close window: state and shared window both cleared.
    assert!(rt.request_close_window("duplicates"));
    frame(&mut rt);
    assert!(rt.shared_window_keys().is_empty());
    assert!(rt.state.duplicate.is_none());
}

#[test]
fn duplicate_thumbnails_are_isolated_from_main_cache_and_retried() {
    let mut fx = Fixture::new("查重封面");
    let a_id = fx.add_file("视频/dup-a.mp4", MediaKind::Video, b"a");
    let b_id = fx.add_file("视频/dup-b.mp4", MediaKind::Video, b"b");
    let mut state = fx.state();

    // Fill the main window's LRU cache to capacity.
    for id in 10_000..(10_000 + frameshelf_ui::thumbs::LRU_CAP as i64) {
        state
            .thumbs
            .insert_synthetic(id, 1, 1, vec![255, 255, 255, 255]);
    }
    assert_eq!(state.thumbs.len(), frameshelf_ui::thumbs::LRU_CAP);

    let result = DuplicateScanResult {
        tolerance_ms: 1000,
        candidates: vec![
            DuplicateCandidate {
                record: state.item_by_id(a_id).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: true,
            },
            DuplicateCandidate {
                record: state.item_by_id(b_id).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: false,
            },
        ],
        ..Default::default()
    };
    let mut dup =
        frameshelf_ui::app_state::DuplicateWindowState::new("视频".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    state.duplicate = Some(dup);
    state.apply_duplicate_result(result);

    // Main grid visibility refresh must not cancel duplicate-window requests.
    state.browse.items.clear();
    state.on_visible_rows(0..0);

    let mut rt = runtime_with(state);
    wait_until(&mut rt, "duplicate thumbnails", |s| {
        s.duplicate
            .as_ref()
            .is_some_and(|d| d.thumbs.get(a_id).is_some() && d.thumbs.get(b_id).is_some())
    });
    // The main window's previously displayed covers were not evicted.
    assert_eq!(rt.state.thumbs.len(), frameshelf_ui::thumbs::LRU_CAP);
    assert!(rt.state.thumbs.get(10_000).is_some());

    // If a duplicate-window cover goes missing, polling retries it.
    rt.update(|s, _| {
        s.duplicate.as_mut().unwrap().thumbs.invalidate(a_id);
    });
    wait_until(&mut rt, "duplicate thumbnail retried", |s| {
        s.duplicate
            .as_ref()
            .is_some_and(|d| d.thumbs.get(a_id).is_some())
    });
    assert_eq!(rt.state.thumbs.len(), frameshelf_ui::thumbs::LRU_CAP);
}

#[test]
fn apply_duplicate_result_builds_visual_groups_and_unmerge() {
    let mut fx = Fixture::new("画面查重");
    let a_id = fx.add_file("视频/one.mp4", MediaKind::Video, b"1");
    let b_id = fx.add_file("视频/two.mp4", MediaKind::Video, b"2");
    let c_id = fx.add_file("视频/three.mp4", MediaKind::Video, b"3");
    let mut state = fx.state();
    let result = DuplicateScanResult {
        groups: vec![],
        candidates: vec![
            DuplicateCandidate {
                record: MediaRecord {
                    id: a_id,
                    location_kind: MediaLocationKind::Library,
                    stored_path: "视频\\one.mp4".to_string(),
                    folder: "视频".to_string(),
                    file_name: "one.mp4".to_string(),
                    kind: MediaKind::Video,
                    size_bytes: 300,
                    last_write_time: TS.to_string(),
                    imported_at: TS.to_string(),
                    rating: 0,
                },
                duration_ms: 5000,
                width: Some(1920),
                height: Some(1080),
                visual_hash: Some(0xFFFF_FFFF_FFFF_FFFF),
                is_suggested_keep: false,
            },
            DuplicateCandidate {
                record: MediaRecord {
                    id: b_id,
                    location_kind: MediaLocationKind::Library,
                    stored_path: "视频\\two.mp4".to_string(),
                    folder: "视频".to_string(),
                    file_name: "two.mp4".to_string(),
                    kind: MediaKind::Video,
                    size_bytes: 200,
                    last_write_time: TS.to_string(),
                    imported_at: TS.to_string(),
                    rating: 0,
                },
                duration_ms: 5100,
                width: Some(1920),
                height: Some(1080),
                visual_hash: Some(0xFFFF_FFFF_FFFF_FFFF),
                is_suggested_keep: false,
            },
            DuplicateCandidate {
                record: MediaRecord {
                    id: c_id,
                    location_kind: MediaLocationKind::Library,
                    stored_path: "视频\\three.mp4".to_string(),
                    folder: "视频".to_string(),
                    file_name: "three.mp4".to_string(),
                    kind: MediaKind::Video,
                    size_bytes: 100,
                    last_write_time: TS.to_string(),
                    imported_at: TS.to_string(),
                    rating: 0,
                },
                duration_ms: 5200,
                width: Some(1920),
                height: Some(1080),
                visual_hash: Some(0),
                is_suggested_keep: false,
            },
        ],
        video_count: 3,
        compared_count: 3,
        unreadable_count: 0,
        missing_count: 0,
        fingerprinted_count: 3,
        fingerprint_missing_count: 0,
        compared_thumbnails: true,
        tolerance_ms: 1000,
        picture_tolerance_percent: 90,
        include_subfolders: false,
    };
    state.select_folder(FolderKey::library("视频"));
    // Install duplicate state without opening the shared window.
    let mut dup =
        frameshelf_ui::app_state::DuplicateWindowState::new("视频".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    dup.apply_result(result, 1000, true);
    state.duplicate = Some(dup);
    // Same-picture cluster: one keep + one removable; different picture is alone.
    let dup = state.duplicate.as_ref().unwrap();
    assert_eq!(dup.groups.len(), 2);
    let same = dup
        .groups
        .iter()
        .find(|g| g.group.visual_kind == DuplicateGroupVisualKind::SamePicture)
        .expect("same picture group");
    assert_eq!(same.group.items.len(), 2);
    let keep = same
        .group
        .items
        .iter()
        .find(|i| i.is_suggested_keep)
        .unwrap();
    assert_eq!(keep.record.id, a_id);
    let alone = dup
        .groups
        .iter()
        .find(|g| g.group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .expect("single picture group");
    assert_eq!(alone.group.items[0].record.id, c_id);
    assert!(!dup.checked_for(&alone.group, &alone.group.items[0]));
    assert_eq!(dup.checked_ids(), vec![b_id]);
}

#[test]
fn duplicate_picture_tolerance_regroups_cached_hashes_without_rescan() {
    let mut fx = Fixture::new("画面容差");
    let a_id = fx.add_file("视频/near-a.mp4", MediaKind::Video, b"1");
    let b_id = fx.add_file("视频/near-b.mp4", MediaKind::Video, b"2");
    let mut state = fx.state();
    state.settings.duplicate_picture_tolerance_percent = 90;

    let make_candidate = |id, file_name: &str, hash: u64| DuplicateCandidate {
        record: MediaRecord {
            id,
            location_kind: MediaLocationKind::Library,
            stored_path: format!("视频\\{file_name}"),
            folder: "视频".to_string(),
            file_name: file_name.to_string(),
            kind: MediaKind::Video,
            size_bytes: 100,
            last_write_time: TS.to_string(),
            imported_at: TS.to_string(),
            rating: 0,
        },
        duration_ms: 5000,
        width: Some(1920),
        height: Some(1080),
        visual_hash: Some(hash),
        is_suggested_keep: false,
    };

    // 两个指纹相差 6 位（相似度 91%）：90% 下成组，95% / 100% 下分开。
    let result = DuplicateScanResult {
        candidates: vec![
            make_candidate(a_id, "near-a.mp4", 0),
            make_candidate(b_id, "near-b.mp4", 0x3F),
        ],
        video_count: 2,
        compared_count: 2,
        fingerprinted_count: 2,
        compared_thumbnails: true,
        tolerance_ms: 1000,
        picture_tolerance_percent: 90,
        ..Default::default()
    };
    let mut dup =
        frameshelf_ui::app_state::DuplicateWindowState::new("视频".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    dup.apply_result(result, 1000, true);
    state.duplicate = Some(dup);
    {
        let dup = state.duplicate.as_ref().unwrap();
        assert_eq!(dup.groups.len(), 1);
        assert_eq!(
            dup.groups[0].group.visual_kind,
            DuplicateGroupVisualKind::SamePicture
        );
        assert_eq!(dup.checked_ids(), vec![b_id]);
    }

    let scans_before = state.duplicate_counters.scans_started;
    state.duplicate_change_picture_tolerance(95);
    assert_eq!(state.duplicate_counters.scans_started, scans_before);
    assert_eq!(state.settings.duplicate_picture_tolerance_percent, 95);
    let dup = state.duplicate.as_ref().unwrap();
    assert_eq!(dup.groups.len(), 2);
    assert!(
        dup.groups
            .iter()
            .all(|group| group.group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
    );
    assert!(dup.checked_ids().is_empty());

    state.duplicate_change_picture_tolerance(100);
    assert_eq!(state.duplicate_counters.scans_started, scans_before);
    assert_eq!(state.settings.duplicate_picture_tolerance_percent, 100);
    // 非法百分比吸附到有效选项。
    state.duplicate_change_picture_tolerance(97);
    assert_eq!(state.settings.duplicate_picture_tolerance_percent, 95);
}

#[test]
fn duplicate_window_second_player_lifecycle_and_close_release() {
    let mut fx = Fixture::new("查重播放");
    let a = fx.add_file("dupA.mp4", MediaKind::Video, b"aaaaaaaaaa");
    let b = fx.add_file("dupB.mp4", MediaKind::Video, b"bbbbbbbbbb");
    let backend = Arc::new(FakeBackend::new());
    let mut state = fx.state_with_backend(Arc::clone(&backend));
    let result = DuplicateScanResult {
        tolerance_ms: 1000,
        candidates: vec![
            DuplicateCandidate {
                record: state.item_by_id(a).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: true,
            },
            DuplicateCandidate {
                record: state.item_by_id(b).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: false,
            },
        ],
        ..Default::default()
    };
    let mut dup = DuplicateWindowState::new("".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    state.duplicate = Some(dup);
    state.apply_duplicate_result(result);
    let mut rt = runtime_with(state);

    rt.state.duplicate_row_click(a, false, false);
    rt.frame(DT);
    rt.state.duplicate_preview_play_pause();
    wait_until(&mut rt, "second player loaded", |s| {
        s.duplicate.as_ref().is_some_and(|d| d.preview.file_loaded)
    });
    let players = backend.players();
    assert_eq!(players.len(), 1);
    let second = Arc::clone(&players[0]);
    assert!(second.loaded_path().is_some());
    assert!(
        rt.state.preview.player.is_none(),
        "main preview not created"
    );
    assert!(
        rt.state
            .duplicate
            .as_ref()
            .is_some_and(|d| d.preview.playback_lease.is_some())
    );

    // Selecting another row stops the previous file and releases its lease.
    rt.state.duplicate_row_click(b, false, false);
    rt.frame(DT);
    assert!(second.state_snapshot().stopped >= 1);
    assert!(
        rt.state
            .duplicate
            .as_ref()
            .is_some_and(|d| d.preview.playback_lease.is_none())
    );

    // Play row B then close the duplicate window: second player is destroyed.
    rt.state.duplicate_preview_play_pause();
    wait_until(&mut rt, "row b loaded", |s| {
        s.duplicate.as_ref().is_some_and(|d| d.preview.file_loaded)
    });
    assert_eq!(backend.players().len(), 1, "second player handle reused");
    rt.update(|s, _| s.on_duplicate_window_closed());
    rt.frame(DT);
    assert!(rt.state.duplicate.is_none());
    assert!(second.destroyed.load(Ordering::Acquire));
}
