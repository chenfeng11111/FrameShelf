//! 移植旧版 `SqliteLibraryStoreTests.cs`。

use std::collections::HashMap;
use std::fs;

use rusqlite::Connection;

use crate::error::Error;
use crate::models::{
    FolderOrderState, FolderSortMode, MediaKind, MediaLocationKind, MediaMetadata, MediaQuery,
    MediaSortField, SortDirection, TagMatchMode,
};
use crate::store::SqliteLibraryStore;
use crate::store::util::format_utc_now;
use crate::traits::LibraryBackend;

use super::{
    TestLibrary, combine, date_timestamp, expect_invalid, expect_not_found, library_record,
    library_record_full, library_video, referenced_record, utc_timestamp,
};

fn names(
    store: &SqliteLibraryStore,
    field: MediaSortField,
    direction: SortDirection,
) -> Vec<String> {
    store
        .query_media(&MediaQuery {
            sort_field: field,
            sort_direction: direction,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|record| record.file_name)
        .collect()
}

#[test]
fn initialize_is_idempotent_and_creates_schema() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store.initialize().unwrap();
    store.initialize().unwrap();

    assert!(test.database_path().exists());
    assert_eq!(store.count_media(&MediaQuery::default()).unwrap(), 0);
}

#[test]
fn initialize_rejects_newer_schema_version() {
    let test = TestLibrary::new();

    {
        let store = test.open_store();
        assert_eq!(store.count_media(&MediaQuery::default()).unwrap(), 0);
    }

    {
        let connection = Connection::open(test.database_path()).unwrap();
        connection
            .execute(
                "UPDATE library_info SET value = '3' WHERE key = 'schema_version';",
                [],
            )
            .unwrap();
    }

    let error = SqliteLibraryStore::open_library(test.library()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unsupported: 该资源库由更新版本的 FrameShelf 创建，无法打开。"
    );
}

#[test]
fn add_media_returns_ids_and_skips_duplicates() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let first = library_record(&combine(&["旅行", "a.jpg"]), "a.jpg");
    let second = library_video(&combine(&["旅行", "b.mp4"]), "b.mp4");

    let inserted = store.add_media(&[first.clone(), second.clone()]).unwrap();
    assert_eq!(inserted.len(), 2);
    assert!(inserted.iter().all(|record| record.id > 0));
    assert_ne!(inserted[0].id, inserted[1].id);
    assert!(!inserted[0].imported_at.is_empty());

    let duplicate = store.add_media(&[first, second]).unwrap();
    assert!(duplicate.is_empty());
    assert_eq!(store.count_media(&MediaQuery::default()).unwrap(), 2);
}

#[test]
fn add_media_defaults_imported_at_to_utc_now() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let before = format_utc_now();
    let mut record = library_record("a.jpg", "a.jpg");
    record.imported_at = String::new();
    let inserted = store.add_media(&[record]).unwrap();
    let after = format_utc_now();

    let imported_at = &inserted[0].imported_at;
    assert!(imported_at >= &before, "{imported_at} < {before}");
    assert!(imported_at <= &after, "{imported_at} > {after}");
    assert!(imported_at.ends_with("+00:00"));
}

#[test]
fn folder_filter_does_not_match_sibling_with_shared_prefix() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[
            library_record("root.jpg", "root.jpg"),
            library_record(&combine(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            library_record(&combine(&["旅行2", "c.jpg"]), "c.jpg"),
        ])
        .unwrap();

    let exact = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some("旅行".to_string()),
            include_subfolders: false,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        exact
            .iter()
            .map(|record| record.stored_path.clone())
            .collect::<Vec<_>>(),
        [combine(&["旅行", "a.jpg"])]
    );

    let with_subfolders = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some("旅行".to_string()),
            include_subfolders: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        with_subfolders
            .iter()
            .map(|record| record.stored_path.clone())
            .collect::<Vec<_>>(),
        [
            combine(&["旅行", "a.jpg"]),
            combine(&["旅行", "2024", "b.jpg"]),
        ]
    );

    let root_with_subfolders = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some(String::new()),
            include_subfolders: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(root_with_subfolders.len(), 4);
}

#[test]
fn location_kind_filter_separates_library_and_referenced_media() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let external_path = test
        .workspace()
        .join("外部")
        .join("x.jpg")
        .to_string_lossy()
        .into_owned();

    store
        .add_media(&[
            library_record("inside.jpg", "inside.jpg"),
            referenced_record(&external_path),
        ])
        .unwrap();

    let library_only = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            ..Default::default()
        })
        .unwrap();
    let referenced_only = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Referenced),
            ..Default::default()
        })
        .unwrap();

    assert_eq!(library_only.len(), 1);
    assert_eq!(library_only[0].stored_path, "inside.jpg");
    assert_eq!(referenced_only.len(), 1);
    assert_eq!(referenced_only[0].stored_path, external_path);
}

#[test]
fn rating_filters_work_together() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
            library_record("c.jpg", "c.jpg"),
        ])
        .unwrap();

    store.set_rating(&[inserted[0].id], 0).unwrap();
    store.set_rating(&[inserted[1].id], 3).unwrap();
    store.set_rating(&[inserted[2].id], 5).unwrap();

    let unrated = store
        .query_media(&MediaQuery {
            unrated_only: true,
            ..Default::default()
        })
        .unwrap();
    let four_and_up = store
        .query_media(&MediaQuery {
            min_rating: Some(4),
            ..Default::default()
        })
        .unwrap();
    let rated_only = store
        .query_media(&MediaQuery {
            min_rating: Some(3),
            ..Default::default()
        })
        .unwrap();

    assert_eq!(
        unrated
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["a.jpg"]
    );
    assert_eq!(
        four_and_up
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["c.jpg"]
    );
    let mut rated_names: Vec<&str> = rated_only
        .iter()
        .map(|record| record.file_name.as_str())
        .collect();
    rated_names.sort_unstable();
    assert_eq!(rated_names, ["b.jpg", "c.jpg"]);
}

#[test]
fn tag_filters_support_all_and_any() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
            library_record("c.jpg", "c.jpg"),
        ])
        .unwrap();

    let tag_a = store.create_tag("A", None).unwrap();
    let tag_b = store.create_tag("B", None).unwrap();
    let tag_c = store.create_tag("C", None).unwrap();

    store.add_tag_to_media(&[inserted[0].id], tag_a.id).unwrap();
    store.add_tag_to_media(&[inserted[0].id], tag_b.id).unwrap();
    store.add_tag_to_media(&[inserted[1].id], tag_a.id).unwrap();
    store.add_tag_to_media(&[inserted[2].id], tag_c.id).unwrap();

    let all = store
        .query_media(&MediaQuery {
            tag_ids: vec![tag_a.id, tag_b.id],
            tag_match: TagMatchMode::All,
            ..Default::default()
        })
        .unwrap();
    let any = store
        .query_media(&MediaQuery {
            tag_ids: vec![tag_b.id, tag_c.id],
            tag_match: TagMatchMode::Any,
            ..Default::default()
        })
        .unwrap();

    assert_eq!(
        all.iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["a.jpg"]
    );
    let mut any_names: Vec<&str> = any.iter().map(|record| record.file_name.as_str()).collect();
    any_names.sort_unstable();
    assert_eq!(any_names, ["a.jpg", "c.jpg"]);
}

#[test]
fn search_treats_percent_and_underscore_as_literals() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[
            library_record("100%.jpg", "100%.jpg"),
            library_record("1000.jpg", "1000.jpg"),
            library_record("a_b.jpg", "a_b.jpg"),
            library_record("axb.jpg", "axb.jpg"),
        ])
        .unwrap();

    let percent = store
        .query_media(&MediaQuery {
            search_text: Some("%".to_string()),
            ..Default::default()
        })
        .unwrap();
    let underscore = store
        .query_media(&MediaQuery {
            search_text: Some("_".to_string()),
            ..Default::default()
        })
        .unwrap();
    let number = store
        .query_media(&MediaQuery {
            search_text: Some("100".to_string()),
            ..Default::default()
        })
        .unwrap();

    assert_eq!(
        percent
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["100%.jpg"]
    );
    assert_eq!(
        underscore
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["a_b.jpg"]
    );
    let mut number_names: Vec<&str> = number
        .iter()
        .map(|record| record.file_name.as_str())
        .collect();
    number_names.sort_unstable();
    assert_eq!(number_names, ["100%.jpg", "1000.jpg"]);
}

#[test]
fn every_sort_field_and_direction_is_supported() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let a = library_record_full(
        "a.jpg",
        "a.jpg",
        100,
        &date_timestamp(2024, 1, 1),
        &date_timestamp(2024, 1, 3),
        5,
        MediaKind::Image,
    );
    let b = library_record_full(
        "b.jpg",
        "b.jpg",
        300,
        &date_timestamp(2024, 3, 1),
        &date_timestamp(2024, 1, 2),
        2,
        MediaKind::Image,
    );
    let c = library_record_full(
        "c.jpg",
        "c.jpg",
        200,
        &date_timestamp(2024, 2, 1),
        &date_timestamp(2024, 1, 1),
        0,
        MediaKind::Image,
    );

    store.add_media(&[b, a, c]).unwrap();

    assert_eq!(
        names(&store, MediaSortField::FileName, SortDirection::Ascending),
        ["a.jpg", "b.jpg", "c.jpg"]
    );
    assert_eq!(
        names(&store, MediaSortField::FileName, SortDirection::Descending),
        ["c.jpg", "b.jpg", "a.jpg"]
    );
    assert_eq!(
        names(&store, MediaSortField::Size, SortDirection::Ascending),
        ["a.jpg", "c.jpg", "b.jpg"]
    );
    assert_eq!(
        names(&store, MediaSortField::Size, SortDirection::Descending),
        ["b.jpg", "c.jpg", "a.jpg"]
    );
    assert_eq!(
        names(
            &store,
            MediaSortField::LastWriteTime,
            SortDirection::Ascending
        ),
        ["a.jpg", "c.jpg", "b.jpg"]
    );
    assert_eq!(
        names(
            &store,
            MediaSortField::LastWriteTime,
            SortDirection::Descending
        ),
        ["b.jpg", "c.jpg", "a.jpg"]
    );
    assert_eq!(
        names(&store, MediaSortField::Rating, SortDirection::Ascending),
        ["c.jpg", "b.jpg", "a.jpg"]
    );
    assert_eq!(
        names(&store, MediaSortField::Rating, SortDirection::Descending),
        ["a.jpg", "b.jpg", "c.jpg"]
    );
    assert_eq!(
        names(&store, MediaSortField::ImportedAt, SortDirection::Ascending),
        ["c.jpg", "b.jpg", "a.jpg"]
    );
    assert_eq!(
        names(
            &store,
            MediaSortField::ImportedAt,
            SortDirection::Descending
        ),
        ["a.jpg", "b.jpg", "c.jpg"]
    );
}

#[test]
fn random_sort_repeats_the_order_of_the_same_seed_and_moves_for_another_seed() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let records: Vec<_> = (1..=40)
        .map(|index| {
            let name = format!("file{index:02}.jpg");
            library_record(&name, &name)
        })
        .collect();
    store.add_media(&records).unwrap();

    let names_for = |seed: i32| -> Vec<String> {
        store
            .query_media(&MediaQuery {
                sort_field: MediaSortField::Random,
                random_seed: seed,
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|record| record.file_name)
            .collect()
    };

    let first = names_for(7);
    let second = names_for(7);
    let other = names_for(8);

    assert_eq!(first, second);
    assert_ne!(first, other);
    let mut first_sorted = first.clone();
    let mut other_sorted = other.clone();
    first_sorted.sort();
    other_sorted.sort();
    assert_eq!(first_sorted, other_sorted);

    let original: Vec<String> = (1..=40)
        .map(|index| format!("file{index:02}.jpg"))
        .collect();
    assert_ne!(first, original);

    let descending: Vec<String> = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::Random,
            sort_direction: SortDirection::Descending,
            random_seed: 7,
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|record| record.file_name)
        .collect();
    assert_eq!(first, descending);
}

#[test]
fn duration_sort_treats_non_video_files_as_zero() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let image = library_record("a.jpg", "a.jpg");
    let short_video = library_video("b.mp4", "b.mp4");
    let long_video = library_video("c.mp4", "c.mp4");
    let pending_video = library_video("d.mp4", "d.mp4");

    let inserted = store
        .add_media(&[long_video, image, short_video, pending_video])
        .unwrap();
    let ids: HashMap<String, i64> = inserted
        .iter()
        .map(|record| (record.file_name.clone(), record.id))
        .collect();

    // 图片也被写入了时长：由媒体类型决定它按零计算。
    store
        .save_metadata(
            ids["a.jpg"],
            &MediaMetadata {
                duration_ms: Some(90_000),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .save_metadata(
            ids["b.mp4"],
            &MediaMetadata {
                duration_ms: Some(5_000),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .save_metadata(
            ids["c.mp4"],
            &MediaMetadata {
                duration_ms: Some(30_000),
                ..Default::default()
            },
        )
        .unwrap();

    assert_eq!(
        names(&store, MediaSortField::Duration, SortDirection::Ascending),
        ["a.jpg", "d.mp4", "b.mp4", "c.mp4"]
    );
    assert_eq!(
        names(&store, MediaSortField::Duration, SortDirection::Descending),
        ["c.mp4", "b.mp4", "a.jpg", "d.mp4"]
    );
}

#[test]
fn rename_changes_the_stored_path_and_file_name() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[library_record(&combine(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    store
        .rename_media(inserted[0].id, &combine(&["照片", "b.jpg"]), "b.jpg")
        .unwrap();

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].stored_path, combine(&["照片", "b.jpg"]));
    assert_eq!(records[0].file_name, "b.jpg");
    assert_eq!(records[0].folder, "照片");
}

#[test]
fn single_row_media_updates_report_missing_ids() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let expected = "媒体记录不存在（id=9999）。";
    expect_not_found(
        store.update_file_state(9_999, 1, &utc_timestamp(2025, 1, 1, 0, 0, 0)),
        expected,
    );
    expect_not_found(store.move_media(9_999, "a.jpg", ""), expected);
    expect_not_found(store.rename_media(9_999, "a.jpg", "a.jpg"), expected);
}

#[test]
fn rename_folder_rewrites_the_paths_of_the_folder_and_its_subfolders() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let referenced_path = test
        .workspace()
        .join("外部")
        .join("ref.jpg")
        .to_string_lossy()
        .into_owned();

    store
        .add_media(&[
            library_record(&combine(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            library_record(&combine(&["旅行2", "c.jpg"]), "c.jpg"),
            library_record("d.jpg", "d.jpg"),
            referenced_record(&referenced_path),
        ])
        .unwrap();

    let updated = store.rename_folder("旅行", "相册").unwrap();
    assert_eq!(updated, 2);

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let find = |file_name: &str| {
        records
            .iter()
            .find(|record| record.file_name == file_name)
            .unwrap()
    };

    assert_eq!(find("a.jpg").stored_path, combine(&["相册", "a.jpg"]));
    assert_eq!(
        find("b.jpg").stored_path,
        combine(&["相册", "2024", "b.jpg"])
    );
    assert_eq!(find("b.jpg").folder, combine(&["相册", "2024"]));
    assert_eq!(find("c.jpg").stored_path, combine(&["旅行2", "c.jpg"]));
    assert_eq!(find("d.jpg").stored_path, "d.jpg");
    assert_eq!(find("ref.jpg").stored_path, referenced_path);
}

#[test]
fn rename_folder_treats_like_wildcards_in_the_folder_name_as_literals() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[
            library_record(&combine(&["100%_a", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["1000xa", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let updated = store.rename_folder("100%_a", "已满").unwrap();
    assert_eq!(updated, 1);

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let a = records
        .iter()
        .find(|record| record.file_name == "a.jpg")
        .unwrap();
    let b = records
        .iter()
        .find(|record| record.file_name == "b.jpg")
        .unwrap();
    assert_eq!(a.folder, "已满");
    assert_eq!(b.stored_path, combine(&["1000xa", "b.jpg"]));
}

#[test]
fn rename_folder_can_rename_a_nested_subfolder() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[
            library_record(&combine(&["旅行", "2024", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["旅行", "2025", "b.jpg"]), "b.jpg"),
            library_record(&combine(&["旅行", "c.jpg"]), "c.jpg"),
        ])
        .unwrap();

    let updated = store
        .rename_folder(&combine(&["旅行", "2024"]), &combine(&["旅行", "存档"]))
        .unwrap();
    assert_eq!(updated, 1);

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let find = |file_name: &str| {
        records
            .iter()
            .find(|record| record.file_name == file_name)
            .unwrap()
    };
    assert_eq!(
        find("a.jpg").stored_path,
        combine(&["旅行", "存档", "a.jpg"])
    );
    assert_eq!(
        find("b.jpg").stored_path,
        combine(&["旅行", "2025", "b.jpg"])
    );
    assert_eq!(find("c.jpg").stored_path, combine(&["旅行", "c.jpg"]));
}

#[test]
fn setting_rating_outside_range_throws() {
    let test = TestLibrary::new();
    let store = test.open_store();
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    expect_invalid(
        store.set_rating(&[inserted[0].id], 6),
        "评分必须在 0 到 5 之间。",
    );
    expect_invalid(
        store.set_rating(&[inserted[0].id], -1),
        "评分必须在 0 到 5 之间。",
    );
}

#[test]
fn remove_media_cascades_tags_and_metadata() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();
    let tag = store.create_tag("风景", None).unwrap();

    store.add_tag_to_media(&[inserted[0].id], tag.id).unwrap();
    store
        .save_metadata(
            inserted[0].id,
            &MediaMetadata {
                width: Some(100),
                height: Some(50),
                ..Default::default()
            },
        )
        .unwrap();

    store.remove_media(&[inserted[0].id]).unwrap();

    assert!(
        store
            .query_media(&MediaQuery::default())
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.get_metadata(inserted[0].id).unwrap(), None);
    assert!(store.get_all_media_tags().unwrap().is_empty());
    let tags = store.get_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].media_count, 0);
}

#[test]
fn remove_media_in_folder_deletes_the_folder_and_its_subfolders_only() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let referenced_path = test
        .workspace()
        .join("外部")
        .join("ref.jpg")
        .to_string_lossy()
        .into_owned();
    let inserted = store
        .add_media(&[
            library_record("root.jpg", "root.jpg"),
            library_record(&combine(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            library_record(&combine(&["旅行2", "c.jpg"]), "c.jpg"),
            referenced_record(&referenced_path),
        ])
        .unwrap();

    let mut removed_ids = store.remove_media_in_folder("旅行").unwrap();
    removed_ids.sort_unstable();
    let mut expected_ids = vec![inserted[1].id, inserted[2].id];
    expected_ids.sort_unstable();
    assert_eq!(removed_ids, expected_ids);

    let mut remaining: Vec<String> = store
        .query_media(&MediaQuery::default())
        .unwrap()
        .into_iter()
        .map(|record| record.stored_path)
        .collect();
    remaining.sort();
    let mut expected_remaining = vec![
        "root.jpg".to_string(),
        combine(&["旅行2", "c.jpg"]),
        referenced_path,
    ];
    expected_remaining.sort();
    assert_eq!(remaining, expected_remaining);
}

#[test]
fn remove_media_in_folder_treats_wildcard_characters_literally() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .add_media(&[
            library_record(&combine(&["100%_a", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["100%_ab", "b.jpg"]), "b.jpg"),
            library_record(&combine(&["100%_a", "子", "c.jpg"]), "c.jpg"),
        ])
        .unwrap();

    let removed_ids = store.remove_media_in_folder("100%_a").unwrap();
    assert_eq!(removed_ids.len(), 2);
    let remaining: Vec<String> = store
        .query_media(&MediaQuery::default())
        .unwrap()
        .into_iter()
        .map(|record| record.stored_path)
        .collect();
    assert_eq!(remaining, [combine(&["100%_ab", "b.jpg"])]);
}

#[test]
fn tags_can_be_created_renamed_and_deleted() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let first = store.create_tag("  Travel  ", None).unwrap();
    let second = store.create_tag("风景", None).unwrap();

    assert_eq!(first.name, "Travel");

    expect_invalid(store.create_tag("travel", None), "标签“travel”已存在。");

    assert!(matches!(
        store.create_tag("   ", None),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.create_tag(&"x".repeat(51), None),
        Err(Error::Invalid(_))
    ));

    store.rename_tag(first.id, "travel").unwrap();
    expect_invalid(
        store.rename_tag(second.id, "TRAVEL"),
        "标签“TRAVEL”已存在。",
    );

    let mut tag_names: Vec<String> = store
        .get_tags()
        .unwrap()
        .into_iter()
        .map(|tag| tag.name)
        .collect();
    tag_names.sort();
    assert_eq!(tag_names, ["travel", "风景"]);

    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();
    store
        .add_tag_to_media(&[inserted[0].id], second.id)
        .unwrap();
    assert_eq!(store.get_all_media_tags().unwrap().len(), 1);

    store.delete_tag(second.id).unwrap();

    assert!(store.get_all_media_tags().unwrap().is_empty());
    let tags = store.get_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "travel");
}

#[test]
fn tag_counts_and_media_tag_lookup_track_assignments() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
        ])
        .unwrap();

    let tag = store.create_tag("精选", None).unwrap();

    store
        .add_tag_to_media(&[inserted[0].id, inserted[1].id], tag.id)
        .unwrap();
    store.add_tag_to_media(&[inserted[0].id], tag.id).unwrap();

    let tags = store.get_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].media_count, 2);

    let by_media = store.get_all_media_tags().unwrap();
    assert_eq!(by_media.len(), 2);
    assert_eq!(by_media[&inserted[0].id][0].name, "精选");

    store
        .remove_tag_from_media(&[inserted[0].id], tag.id)
        .unwrap();

    let tags = store.get_tags().unwrap();
    assert_eq!(tags[0].media_count, 1);
    let by_media = store.get_all_media_tags().unwrap();
    assert_eq!(by_media.len(), 1);
    assert!(by_media.contains_key(&inserted[1].id));
}

#[test]
fn adding_a_missing_tag_to_media_is_rejected() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    expect_not_found(
        store.add_tag_to_media(&[inserted[0].id], 9_999),
        "标签不存在。",
    );
    assert!(store.get_all_media_tags().unwrap().is_empty());
}

#[test]
fn media_tag_lookup_reports_each_tags_media_count() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
            library_record("c.jpg", "c.jpg"),
        ])
        .unwrap();
    let ids: Vec<i64> = inserted.iter().map(|record| record.id).collect();

    let shared = store.create_tag("共享", None).unwrap();
    let solo = store.create_tag("独有", None).unwrap();
    store.add_tag_to_media(&ids, shared.id).unwrap();
    store.add_tag_to_media(&[ids[0]], solo.id).unwrap();

    let by_media = store.get_all_media_tags().unwrap();
    let count_of = |media_id: i64, tag_id: i64| {
        by_media[&media_id]
            .iter()
            .find(|tag| tag.id == tag_id)
            .unwrap()
            .media_count
    };
    assert_eq!(count_of(ids[0], shared.id), 3);
    assert_eq!(count_of(ids[1], shared.id), 3);
    assert_eq!(count_of(ids[0], solo.id), 1);

    // 每个媒体的标签按名称排序。
    let names: Vec<&str> = by_media[&ids[0]]
        .iter()
        .map(|tag| tag.name.as_str())
        .collect();
    assert_eq!(names, ["共享", "独有"]);
}

#[test]
fn tag_groups_can_be_created_renamed_and_deleted() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let scenes = store.create_tag_group("  Scenes  ").unwrap();
    let styles = store.create_tag_group("Styles").unwrap();

    assert_eq!(scenes.name, "Scenes");

    expect_invalid(store.create_tag_group("scenes"), "分组“scenes”已存在。");
    assert!(matches!(
        store.create_tag_group("   "),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.create_tag_group(&"x".repeat(51)),
        Err(Error::Invalid(_))
    ));

    store.rename_tag_group(scenes.id, "places").unwrap();
    expect_invalid(
        store.rename_tag_group(styles.id, "PLACES"),
        "分组“PLACES”已存在。",
    );

    let mut group_names: Vec<String> = store
        .get_tag_groups()
        .unwrap()
        .into_iter()
        .map(|group| group.name)
        .collect();
    group_names.sort_by_key(|name| name.to_lowercase());
    assert_eq!(group_names, ["places", "Styles"]);

    let tag = store.create_tag("Forest", Some(scenes.id)).unwrap();
    assert_eq!(tag.group_id, Some(scenes.id));
    assert_eq!(store.get_tags().unwrap()[0].group_id, Some(scenes.id));

    store.delete_tag_group(scenes.id).unwrap();

    assert!(
        !store
            .get_tag_groups()
            .unwrap()
            .iter()
            .any(|group| group.id == scenes.id)
    );
    assert_eq!(store.get_tags().unwrap()[0].group_id, None);
}

#[test]
fn tags_can_be_moved_between_tag_groups() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let scenes = store.create_tag_group("Scenes").unwrap();
    let styles = store.create_tag_group("Styles").unwrap();
    let tag = store.create_tag("Forest", None).unwrap();

    assert_eq!(tag.group_id, None);

    store.set_tag_group(tag.id, Some(scenes.id)).unwrap();
    assert_eq!(store.get_tags().unwrap()[0].group_id, Some(scenes.id));

    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();
    store.add_tag_to_media(&[inserted[0].id], tag.id).unwrap();
    store.set_tag_group(tag.id, Some(styles.id)).unwrap();

    let by_media = store.get_all_media_tags().unwrap();
    assert_eq!(by_media[&inserted[0].id][0].group_id, Some(styles.id));

    store.set_tag_group(tag.id, None).unwrap();
    assert_eq!(store.get_tags().unwrap()[0].group_id, None);

    expect_invalid(store.set_tag_group(tag.id, Some(12_345)), "分组不存在。");
    expect_invalid(store.create_tag("Mono", Some(12_345)), "分组不存在。");
}

#[test]
fn libraries_created_before_tag_groups_gain_the_group_column() {
    let test = TestLibrary::new();
    fs::create_dir_all(test.library().data_directory()).unwrap();

    {
        let connection = Connection::open(test.database_path()).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE library_info (key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO library_info (key, value) VALUES ('schema_version', '1');
CREATE TABLE tags (
    id   INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
INSERT INTO tags (name) VALUES ('风景');",
            )
            .unwrap();
    }

    let store = test.open_store();
    let group = store.create_tag_group("题材").unwrap();
    let tags = store.get_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "风景");
    assert_eq!(tags[0].group_id, None);

    store.set_tag_group(tags[0].id, Some(group.id)).unwrap();
    assert_eq!(store.get_tags().unwrap()[0].group_id, Some(group.id));
}

#[test]
fn metadata_round_trip_and_upsert() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[library_video("clip.mp4", "clip.mp4")])
        .unwrap();
    let extracted_at = utc_timestamp(2024, 5, 1, 12, 0, 0);

    store
        .save_metadata(
            inserted[0].id,
            &MediaMetadata {
                width: Some(1920),
                height: Some(1080),
                duration_ms: Some(12_345),
                video_codec: Some("h264".to_string()),
                audio_codec: Some("aac".to_string()),
                bitrate: Some(8_000_000),
                frame_rate: Some(29.97),
                extracted_at: extracted_at.clone(),
            },
        )
        .unwrap();

    let metadata = store.get_metadata(inserted[0].id).unwrap().unwrap();
    assert_eq!(metadata.width, Some(1920));
    assert_eq!(metadata.height, Some(1080));
    assert_eq!(metadata.duration_ms, Some(12_345));
    assert_eq!(metadata.video_codec.as_deref(), Some("h264"));
    assert_eq!(metadata.audio_codec.as_deref(), Some("aac"));
    assert_eq!(metadata.bitrate, Some(8_000_000));
    assert!((metadata.frame_rate.unwrap() - 29.97).abs() < 0.001);
    assert_eq!(metadata.extracted_at, extracted_at);

    let next_day = utc_timestamp(2024, 5, 2, 12, 0, 0);
    store
        .save_metadata(
            inserted[0].id,
            &MediaMetadata {
                width: Some(640),
                extracted_at: next_day.clone(),
                ..Default::default()
            },
        )
        .unwrap();

    let metadata = store.get_metadata(inserted[0].id).unwrap().unwrap();
    assert_eq!(metadata.width, Some(640));
    assert_eq!(metadata.height, None);
    assert_eq!(metadata.duration_ms, None);
    assert_eq!(metadata.extracted_at, next_day);
}

#[test]
fn folder_listing_counts_media_per_folder() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let external_folder = test.workspace().join("外部");
    let external_path = external_folder.join("c.jpg");

    store
        .add_media(&[
            library_record("root.jpg", "root.jpg"),
            library_record(&combine(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&combine(&["旅行", "b.jpg"]), "b.jpg"),
            referenced_record(&external_path.to_string_lossy()),
        ])
        .unwrap();

    let folders = store.get_folders().unwrap();
    assert_eq!(folders.len(), 3);

    let library_root = folders
        .iter()
        .find(|entry| entry.location_kind == MediaLocationKind::Library && entry.folder.is_empty())
        .unwrap();
    assert_eq!(library_root.count, 1);

    let travel = folders
        .iter()
        .find(|entry| entry.location_kind == MediaLocationKind::Library && entry.folder == "旅行")
        .unwrap();
    assert_eq!(travel.count, 2);

    let external_folder_text = external_folder.to_string_lossy().into_owned();
    let external = folders
        .iter()
        .find(|entry| {
            entry.location_kind == MediaLocationKind::Referenced
                && entry.folder == external_folder_text
        })
        .unwrap();
    assert_eq!(external.count, 1);
}

#[test]
fn update_file_state_changes_size_and_timestamp() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let mut record = library_record("a.jpg", "a.jpg");
    record.size_bytes = 10;
    let inserted = store.add_media(&[record]).unwrap();
    let new_timestamp = utc_timestamp(2025, 2, 3, 4, 5, 6);

    store
        .update_file_state(inserted[0].id, 999, &new_timestamp)
        .unwrap();

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].size_bytes, 999);
    assert_eq!(records[0].last_write_time, new_timestamp);
}

#[test]
fn timestamps_round_trip_through_iso_storage() {
    let test = TestLibrary::new();
    let store = test.open_store();

    // 存储层按模型约定原样保存 RFC 3339 文本（含偏移），不重新格式化。
    let local_offset = "2024-06-07T08:09:10.0000000+08:00";
    let mut record = library_record("a.jpg", "a.jpg");
    record.last_write_time = local_offset.to_string();
    record.imported_at = local_offset.to_string();
    store.add_media(&[record]).unwrap();

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].last_write_time, local_offset);
    assert_eq!(records[0].imported_at, local_offset);
}

#[test]
fn large_id_lists_are_processed_in_chunks() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let records: Vec<_> = (0..950)
        .map(|index| {
            let file_name = format!("{index:04}.jpg");
            let stored_path = combine(&["批量", &file_name]);
            library_record(&stored_path, &file_name)
        })
        .collect();

    let inserted = store.add_media(&records).unwrap();
    let ids: Vec<i64> = inserted.iter().map(|record| record.id).collect();
    assert_eq!(ids.len(), 950);

    store.set_rating(&ids, 4).unwrap();
    assert_eq!(
        store
            .count_media(&MediaQuery {
                min_rating: Some(4),
                ..Default::default()
            })
            .unwrap(),
        950
    );

    let tag = store.create_tag("批量", None).unwrap();
    store.add_tag_to_media(&ids, tag.id).unwrap();
    assert_eq!(store.get_tags().unwrap()[0].media_count, 950);

    store.remove_tag_from_media(&ids, tag.id).unwrap();
    assert_eq!(store.get_tags().unwrap()[0].media_count, 0);

    store.remove_media(&ids).unwrap();
    assert_eq!(store.count_media(&MediaQuery::default()).unwrap(), 0);
}

#[test]
fn videos_without_metadata_query_returns_pending_videos_in_id_order() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let inserted = store
        .add_media(&[
            library_video(&combine(&["a", "known.mp4"]), "known.mp4"),
            library_video(&combine(&["a", "pending.mp4"]), "pending.mp4"),
            library_record(&combine(&["a", "photo.jpg"]), "photo.jpg"),
            library_video(&combine(&["b", "other.mp4"]), "other.mp4"),
        ])
        .unwrap();

    let ids: HashMap<String, i64> = inserted
        .iter()
        .map(|record| (record.file_name.clone(), record.id))
        .collect();

    // 已分析过的视频不再处于待处理状态，即使它没有产出可用的值。
    store
        .save_metadata(
            ids["known.mp4"],
            &MediaMetadata {
                duration_ms: Some(12_000),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .save_metadata(ids["pending.mp4"], &MediaMetadata::default())
        .unwrap();

    let everything = MediaQuery::default();
    let folder_a = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some("a".to_string()),
        ..Default::default()
    };

    assert_eq!(store.count_videos_without_metadata(&everything).unwrap(), 1);
    assert_eq!(
        store
            .query_videos_without_metadata(&everything, 0, 10)
            .unwrap()
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        ["other.mp4"]
    );

    // 查询范围把结果限制在一个文件夹内，游标按媒体 id 前进。
    assert!(
        store
            .query_videos_without_metadata(&folder_a, 0, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.count_videos_without_metadata(&folder_a).unwrap(), 0);

    assert!(
        store
            .query_videos_without_metadata(&everything, ids["other.mp4"], 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .query_videos_without_metadata(&everything, 0, 1)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn query_of_many_rows_returns_all_records() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let records: Vec<_> = (0..1500)
        .map(|index| {
            let name = format!("video{index:04}.mp4");
            library_video(&name, &name)
        })
        .collect();
    store.add_media(&records).unwrap();

    let result = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::Duration,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(result.len(), 1500);
    assert_eq!(result[0].file_name, "video0000.mp4");
}

#[test]
fn new_library_has_no_folder_order() {
    let test = TestLibrary::new();
    let store = test.open_store();

    let state = store.get_folder_order().unwrap();
    assert_eq!(state.mode, FolderSortMode::Name);
    assert!(state.folders.is_empty());
}

#[test]
fn folder_order_survives_reopening_the_library() {
    let test = TestLibrary::new();

    {
        let store = test.open_store();
        store
            .save_folder_order(&FolderOrderState {
                mode: FolderSortMode::Manual,
                folders: vec!["旅行".to_string(), "照片".to_string(), "Alpha".to_string()],
            })
            .unwrap();

        let saved = store.get_folder_order().unwrap();
        assert_eq!(saved.mode, FolderSortMode::Manual);
        assert_eq!(saved.folders, ["旅行", "照片", "Alpha"]);
    }

    let reopened = SqliteLibraryStore::open_library(test.library()).unwrap();
    let state = reopened.get_folder_order().unwrap();
    assert_eq!(state.mode, FolderSortMode::Manual);
    assert_eq!(state.folders, ["旅行", "照片", "Alpha"]);
}

#[test]
fn saving_folder_order_replaces_mode_and_order() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: vec!["b".to_string(), "a".to_string()],
        })
        .unwrap();
    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Name,
            folders: vec!["a".to_string()],
        })
        .unwrap();

    let state = store.get_folder_order().unwrap();
    assert_eq!(state.mode, FolderSortMode::Name);
    assert_eq!(state.folders, ["a"]);
}

#[test]
fn folder_order_skips_blank_and_repeated_entries() {
    let test = TestLibrary::new();
    let store = test.open_store();

    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: vec![
                "旅行".to_string(),
                " ".to_string(),
                "旅行".to_string(),
                "照片".to_string(),
            ],
        })
        .unwrap();

    assert_eq!(store.get_folder_order().unwrap().folders, ["旅行", "照片"]);
}

#[test]
fn folder_order_dedup_matches_the_ascii_nocase_constraint() {
    let test = TestLibrary::new();
    let store = test.open_store();

    // 主键是 `COLLATE NOCASE`（只折叠 ASCII）：ASCII 大小写变体必须去重，
    // 非 ASCII 大小写变体在数据库里是两个不同的名称，必须都保留。
    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: vec![
                "Alpha".to_string(),
                "ALPHA".to_string(),
                "Ärger".to_string(),
                "ärger".to_string(),
            ],
        })
        .unwrap();

    assert_eq!(
        store.get_folder_order().unwrap().folders,
        ["Alpha", "Ärger", "ärger"]
    );
}

#[test]
fn open_accepts_database_path_and_library_root_path() {
    let test = TestLibrary::new();
    let db_path = test.database_path();

    let by_database_path = SqliteLibraryStore::open(&db_path).unwrap();
    assert_eq!(
        by_database_path.library().database_path(),
        db_path,
        "database path should resolve to the same database"
    );
    drop(by_database_path);

    let root = test.workspace().join("PathOpenedLibrary");
    fs::create_dir_all(&root).unwrap();
    let by_root = SqliteLibraryStore::open(&root).unwrap();
    assert!(root.join(".frameshelf").join("library.db").exists());
    assert_eq!(by_root.count_media(&MediaQuery::default()).unwrap(), 0);
    assert_eq!(
        by_root.library().root_path(),
        root.to_string_lossy(),
        "library root should be normalized"
    );
}

#[test]
fn rating_note_is_stored_per_library_and_normalized() {
    let test = TestLibrary::new();
    let store = test.open_store();

    assert_eq!(store.get_rating_note().unwrap(), "");
    store.save_rating_note("  很棒的素材  ").unwrap();
    assert_eq!(store.get_rating_note().unwrap(), "很棒的素材");

    drop(store);
    let reopened = test.open_store();
    assert_eq!(reopened.get_rating_note().unwrap(), "很棒的素材");

    reopened.save_rating_note("").unwrap();
    assert_eq!(reopened.get_rating_note().unwrap(), "");

    let other = TestLibrary::new();
    let other_store = other.open_store();
    other_store.save_rating_note("另一个资源库").unwrap();
    assert_eq!(other_store.get_rating_note().unwrap(), "另一个资源库");
    assert_eq!(reopened.get_rating_note().unwrap(), "");
}

#[test]
fn query_supports_limit_and_offset_for_pagination() {
    let test = TestLibrary::new();
    let store = test.open_store();
    let records: Vec<_> = (1..=5)
        .map(|index| {
            let name = format!("f{index}.jpg");
            library_record(&name, &name)
        })
        .collect();
    store.add_media(&records).unwrap();

    let names = |query: MediaQuery| {
        store
            .query_media(&query)
            .unwrap()
            .into_iter()
            .map(|record| record.file_name)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        names(MediaQuery {
            limit: Some(2),
            offset: 1,
            ..Default::default()
        }),
        vec!["f2.jpg", "f3.jpg"]
    );
    assert_eq!(
        names(MediaQuery {
            limit: Some(2),
            offset: 4,
            ..Default::default()
        }),
        vec!["f5.jpg"]
    );
    assert_eq!(
        names(MediaQuery {
            offset: 3,
            ..Default::default()
        }),
        vec!["f4.jpg", "f5.jpg"]
    );

    let full_random = names(MediaQuery {
        sort_field: MediaSortField::Random,
        random_seed: 42,
        ..Default::default()
    });
    let paged_random = names(MediaQuery {
        sort_field: MediaSortField::Random,
        random_seed: 42,
        limit: Some(3),
        offset: 1,
        ..Default::default()
    });
    assert_eq!(paged_random, full_random[1..4]);
    assert_eq!(
        store
            .count_media(&MediaQuery {
                limit: Some(1),
                offset: 4,
                ..Default::default()
            })
            .unwrap(),
        5
    );
}

#[test]
fn open_treats_a_missing_dotted_path_as_a_library_root() {
    let test = TestLibrary::new();

    // 尚不存在、带点的目录名不能被当成数据库文件。
    let dotted_root = test.workspace().join("2024.05");
    let by_root = SqliteLibraryStore::open(&dotted_root).unwrap();
    assert_eq!(by_root.library().root_path(), dotted_root.to_string_lossy());
    assert!(dotted_root.join(".frameshelf").join("library.db").exists());
    drop(by_root);

    // 尚不存在的明确数据库文件名仍然是数据库文件。
    let database_path = test.workspace().join("missing").join("library.db");
    let by_database_path = SqliteLibraryStore::open(&database_path).unwrap();
    assert!(database_path.is_file());
    assert_eq!(
        by_database_path
            .count_media(&MediaQuery::default())
            .unwrap(),
        0
    );
    assert!(
        !test
            .workspace()
            .join("missing")
            .join(".frameshelf")
            .exists()
    );
}
