//! 移植旧版 `SqliteLibraryStoreDurationQueryTests.cs`（3 个测试）。

use std::collections::HashMap;

use crate::models::{MediaLocationKind, MediaMetadata, MediaQuery};
use crate::traits::LibraryBackend;

use super::{TestLibrary, combine, library_video};

fn folder_scope(folder: &str, include_subfolders: bool) -> MediaQuery {
    MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(folder.to_string()),
        include_subfolders,
        ..Default::default()
    }
}

#[test]
fn returns_videos_of_the_folder_with_duration_and_resolution_in_length_order() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[
            library_video(&combine(&["旅行", "long.mp4"]), "long.mp4"),
            library_video(&combine(&["旅行", "short.mp4"]), "short.mp4"),
            super::library_record(&combine(&["旅行", "photo.jpg"]), "photo.jpg"),
            library_video(&combine(&["其他", "elsewhere.mp4"]), "elsewhere.mp4"),
        ])
        .unwrap();

    let ids: HashMap<&str, i64> = inserted
        .iter()
        .map(|record| (record.file_name.as_str(), record.id))
        .collect();

    store
        .save_metadata(
            ids["long.mp4"],
            &MediaMetadata {
                duration_ms: Some(90_000),
                width: Some(1920),
                height: Some(1080),
                ..Default::default()
            },
        )
        .unwrap();

    store
        .save_metadata(
            ids["short.mp4"],
            &MediaMetadata {
                duration_ms: Some(12_000),
                width: Some(1280),
                height: Some(720),
                ..Default::default()
            },
        )
        .unwrap();

    let entries = store
        .query_video_durations(&folder_scope("旅行", false))
        .unwrap();

    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["short.mp4", "long.mp4"]
    );
    assert_eq!(entries[0].duration_ms, 12_000);
    assert_eq!(entries[0].width, Some(1280));
    assert_eq!(entries[0].height, Some(720));
    assert_eq!(entries[1].duration_ms, 90_000);
    assert_eq!(entries[1].width, Some(1920));
    assert_eq!(entries[1].height, Some(1080));
}

#[test]
fn video_without_metadata_comes_back_with_zero_duration() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[library_video("unknown.mp4", "unknown.mp4")])
        .unwrap();

    let entries = store
        .query_video_durations(&folder_scope("", false))
        .unwrap();
    let entry = entries
        .first()
        .expect("expected the unknown video to be returned");
    assert_eq!(entry.duration_ms, 0);
    assert_eq!(entry.width, None);
    assert_eq!(entry.height, None);
    assert_eq!(entry.visual_hash, None);
    assert_eq!(entries.len(), 1);
}

#[test]
fn subfolders_only_take_part_when_the_scope_asks_for_them() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[
            library_video(&combine(&["旅行", "top.mp4"]), "top.mp4"),
            library_video(&combine(&["旅行", "2024", "deep.mp4"]), "deep.mp4"),
        ])
        .unwrap();

    let exact = store
        .query_video_durations(&folder_scope("旅行", false))
        .unwrap();
    let recursive = store
        .query_video_durations(&folder_scope("旅行", true))
        .unwrap();

    assert_eq!(
        exact
            .iter()
            .map(|entry| entry.record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["top.mp4"]
    );
    assert_eq!(
        recursive
            .iter()
            .map(|entry| entry.record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["deep.mp4", "top.mp4"]
    );
}
