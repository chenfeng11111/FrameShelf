//! 移植旧版 `MediaMarkerStoreTests.cs`（8 个测试）。

use crate::models::MediaMarker;
use crate::traits::LibraryBackend;

use super::{TestLibrary, expect_invalid, expect_not_found, expect_sqlite_error, library_video};

#[test]
fn a_video_keeps_multiple_markers_in_position_order() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let records = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
        ])
        .unwrap();

    let video = &records[0];
    let other = &records[1];

    store.add_marker(video.id, 30_000, Some("结尾")).unwrap();
    store.add_marker(video.id, 5_000, Some("开场")).unwrap();
    store.add_marker(video.id, 12_000, None).unwrap();
    store
        .add_marker(other.id, 1_000, Some("另一个视频的标记"))
        .unwrap();

    let markers = store.get_markers(video.id).unwrap();

    assert_eq!(
        markers
            .iter()
            .map(|marker| marker.position_ms)
            .collect::<Vec<_>>(),
        [5_000, 12_000, 30_000]
    );
    assert_eq!(markers[0].note, "开场");
    assert_eq!(markers[1].note, "");
    assert_eq!(markers[2].note, "结尾");
    assert!(markers.iter().all(|marker| marker.media_id == video.id));
    assert!(markers.iter().all(|marker| marker.id > 0));
    assert_eq!(store.get_markers(other.id).unwrap().len(), 1);
}

#[test]
fn markers_allow_the_same_position_more_than_once() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store.add_media(&[library_video("a.mp4", "a.mp4")]).unwrap();
    let video = &inserted[0];

    store
        .add_marker(video.id, 8_000, Some("同一个位置的第一个标记"))
        .unwrap();
    store
        .add_marker(video.id, 8_000, Some("同一个位置的第二个标记"))
        .unwrap();

    let markers = store.get_markers(video.id).unwrap();
    assert_eq!(markers.len(), 2);
    assert_ne!(markers[0].id, markers[1].id);
}

#[test]
fn marker_notes_are_trimmed_and_limited() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store.add_media(&[library_video("a.mp4", "a.mp4")]).unwrap();
    let video = &inserted[0];

    let trimmed = store
        .add_marker(video.id, 1_000, Some("  打斗开始  "))
        .unwrap();
    assert_eq!(trimmed.note, "打斗开始");

    let too_long = "长".repeat(MediaMarker::MAX_NOTE_LENGTH + 20);
    let limited = store.add_marker(video.id, 2_000, Some(&too_long)).unwrap();
    assert_eq!(limited.note.chars().count(), MediaMarker::MAX_NOTE_LENGTH);
}

#[test]
fn updating_a_note_keeps_the_position_and_other_markers() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store.add_media(&[library_video("a.mp4", "a.mp4")]).unwrap();
    let video = &inserted[0];

    let first = store.add_marker(video.id, 4_000, Some("旧备注")).unwrap();
    let second = store.add_marker(video.id, 9_000, Some("不要改我")).unwrap();

    store
        .update_marker_note(first.id, Some("  新备注  "))
        .unwrap();

    let markers = store.get_markers(video.id).unwrap();
    assert_eq!(markers.len(), 2);
    assert_eq!(markers[0].position_ms, 4_000);
    assert_eq!(markers[0].note, "新备注");
    assert_eq!(markers[1].note, "不要改我");

    store.update_marker_note(first.id, None).unwrap();
    let reloaded = store.get_markers(video.id).unwrap();
    assert_eq!(
        reloaded
            .iter()
            .find(|marker| marker.id == first.id)
            .unwrap()
            .note,
        ""
    );
    assert_eq!(second.position_ms, 9_000);
}

#[test]
fn removing_one_marker_keeps_the_others() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store.add_media(&[library_video("a.mp4", "a.mp4")]).unwrap();
    let video = &inserted[0];

    let first = store.add_marker(video.id, 4_000, Some("一")).unwrap();
    let second = store.add_marker(video.id, 9_000, Some("二")).unwrap();
    let third = store.add_marker(video.id, 14_000, Some("三")).unwrap();

    store.remove_marker(second.id).unwrap();

    let markers = store.get_markers(video.id).unwrap();
    assert_eq!(
        markers.iter().map(|marker| marker.id).collect::<Vec<_>>(),
        [first.id, third.id]
    );
}

#[test]
fn markers_are_deleted_together_with_their_media() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store.add_media(&[library_video("a.mp4", "a.mp4")]).unwrap();
    let video = &inserted[0];

    store.add_marker(video.id, 4_000, Some("一")).unwrap();
    store.add_marker(video.id, 9_000, Some("二")).unwrap();

    store.remove_media(&[video.id]).unwrap();

    assert!(store.get_markers(video.id).unwrap().is_empty());
}

#[test]
fn negative_marker_positions_are_rejected() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store.add_media(&[library_video("a.mp4", "a.mp4")]).unwrap();
    let video = &inserted[0];

    expect_invalid(
        store.add_marker(video.id, -1, Some("越界")),
        "标记位置不能为负数。",
    );
}

#[test]
fn markers_need_an_existing_media_item() {
    let test = TestLibrary::new();
    let store = test.open_store();

    expect_sqlite_error(store.add_marker(9_999, 1_000, Some("没有这个媒体")));
}

#[test]
fn updating_or_removing_a_missing_marker_is_rejected() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let expected = "标记不存在（id=9999）。";
    expect_not_found(store.update_marker_note(9_999, Some("备注")), expected);
    expect_not_found(store.remove_marker(9_999), expected);
}
