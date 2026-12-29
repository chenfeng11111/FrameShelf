use super::*;

#[test]
fn groups_videos_of_the_folder_and_counts_what_it_had_to_skip() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4", "c.mp4", "broken.mp4"] {
        write_library_file(&library, &combine(&["旅行", name]), name);
    }

    let inserted = store
        .add_media(&[
            library_video(&combine(&["旅行", "a.mp4"]), "a.mp4"),
            library_video(&combine(&["旅行", "b.mp4"]), "b.mp4"),
            library_video(&combine(&["旅行", "c.mp4"]), "c.mp4"),
            library_video(&combine(&["旅行", "broken.mp4"]), "broken.mp4"),
            // 已登记但文件从不在磁盘上：它无法参与比较，只能被上报，而不会被读取。
            library_video(&combine(&["旅行", "gone.mp4"]), "gone.mp4"),
        ])
        .unwrap();

    let ids: HashMap<String, i64> = inserted
        .iter()
        .map(|record| (record.file_name.clone(), record.id))
        .collect();

    save_duration(store.as_ref(), ids["a.mp4"], 10_000);
    save_duration(store.as_ref(), ids["b.mp4"], 10_200);
    save_duration(store.as_ref(), ids["c.mp4"], 60_000);

    let metadata = FakeReader::new(|_path: &Path| Ok(None));
    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("旅行", false),
        &DuplicateScanOptions {
            tolerance_ms: 1_000,
            ..Default::default()
        },
        &NullThumbnails,
        &NullFingerprinter,
        &metadata,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    let group = result.groups.first().expect("应有一个分组");
    assert_eq!(result.groups.len(), 1);
    assert_eq!(file_names(group), ["a.mp4", "b.mp4"]);
    assert_eq!(result.video_count, 5);
    assert_eq!(result.compared_count, 3);
    assert_eq!(result.unreadable_count, 1);
    assert_eq!(result.missing_count, 1);

    // 损坏的文件会被打开一次并记录；缺失的文件则完全不会被打开。
    assert_eq!(metadata.requested(), ["broken.mp4"]);
}

#[test]
fn does_not_read_videos_that_already_have_a_duration_or_lie_outside_the_scope() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    write_library_file(&library, &combine(&["旅行", "inside.mp4"]), "inside");
    write_library_file(&library, &combine(&["其他", "outside.mp4"]), "outside");

    let inserted = store
        .add_media(&[
            library_video(&combine(&["旅行", "inside.mp4"]), "inside.mp4"),
            library_video(&combine(&["其他", "outside.mp4"]), "outside.mp4"),
        ])
        .unwrap();

    save_duration(store.as_ref(), inserted[0].id, 30_000);

    let metadata = FakeReader::new(|_path: &Path| {
        Ok(Some(MediaMetadata {
            duration_ms: Some(30_000),
            ..Default::default()
        }))
    });

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("旅行", false),
        &DuplicateScanOptions::default(),
        &NullThumbnails,
        &NullFingerprinter,
        &metadata,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert!(result.groups.is_empty());
    assert_eq!(metadata.call_count(), 0);
    assert_eq!(result.compared_count, 1);
}

#[test]
fn subfolders_only_take_part_when_asked_for() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    write_library_file(&library, &combine(&["旅行", "top.mp4"]), "top");
    write_library_file(&library, &combine(&["旅行", "2024", "deep.mp4"]), "deep");

    let inserted = store
        .add_media(&[
            library_video(&combine(&["旅行", "top.mp4"]), "top.mp4"),
            library_video(&combine(&["旅行", "2024", "deep.mp4"]), "deep.mp4"),
        ])
        .unwrap();

    save_duration(store.as_ref(), inserted[0].id, 10_000);
    save_duration(store.as_ref(), inserted[1].id, 10_100);

    let metadata = FakeReader::new(|_path: &Path| Ok(None));

    let flat = scan(
        &library,
        store.as_ref(),
        &folder_scope("旅行", false),
        &DuplicateScanOptions::default(),
        &NullThumbnails,
        &NullFingerprinter,
        &metadata,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert!(flat.groups.is_empty());
    assert_eq!(flat.compared_count, 1);

    let recursive = scan(
        &library,
        store.as_ref(),
        &folder_scope("旅行", true),
        &DuplicateScanOptions {
            include_subfolders: true,
            ..Default::default()
        },
        &NullThumbnails,
        &NullFingerprinter,
        &metadata,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    let group = recursive.groups.first().expect("应有一个分组");
    assert_eq!(recursive.groups.len(), 1);
    assert_eq!(file_names(group), ["top.mp4", "deep.mp4"]);
    assert!(recursive.include_subfolders);
}
