use super::*;

#[test]
fn fingerprints_the_thumbnails_so_the_pictures_can_be_compared() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4", "c.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
            library_video("c.mp4", "c.mp4"),
        ])
        .unwrap();

    for record in &inserted {
        save_duration(store.as_ref(), record.id, 10_000);
    }

    // a 和 b 显示相同的画面，c 显示不同的画面。
    let requested = Arc::new(Mutex::new(Vec::new()));
    let requested_sink = Arc::clone(&requested);
    let thumbnails = FakeThumbnails::new(
        move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
            requested_sink
                .lock()
                .unwrap()
                .push(record.file_name.clone());
            Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
        },
    );
    let fingerprinter = FakeFingerprinter::new(|path: &Path| {
        if path.to_string_lossy().contains("c.mp4") {
            Some(u64::MAX)
        } else {
            Some(0)
        }
    });

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions::default(),
        &thumbnails,
        &fingerprinter,
        &FakeReader::new(|_path: &Path| Ok(None)),
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert!(result.compared_thumbnails);
    assert_eq!(result.fingerprinted_count, 3);
    assert_eq!(result.fingerprint_missing_count, 0);
    assert_eq!(requested.lock().unwrap().len(), 3);

    // a 和 b 显示相同的画面，c 显示不同的画面，因此
    // 时长分组被拆成重复的一对和单独的那张不同画面。
    assert_eq!(result.groups.len(), 2);

    let same_picture = &result.groups[0];
    assert_eq!(
        same_picture.visual_kind,
        DuplicateGroupVisualKind::SamePicture
    );
    assert_eq!(file_names(same_picture), ["a.mp4", "b.mp4"]);

    let lone = &result.groups[1];
    assert_eq!(lone.visual_kind, DuplicateGroupVisualKind::SinglePicture);
    assert_eq!(lone.items.len(), 1);
    assert_eq!(lone.items[0].record.file_name, "c.mp4");

    let hashes: HashMap<&str, u64> = same_picture
        .items
        .iter()
        .chain(lone.items.iter())
        .map(|item| {
            (
                item.record.file_name.as_str(),
                item.visual_hash.expect("指纹应已计算"),
            )
        })
        .collect();
    assert_eq!(hashes["a.mp4"], hashes["b.mp4"]);
    assert_ne!(hashes["a.mp4"], hashes["c.mp4"]);
    assert!(thumbnail_fingerprint::distance(hashes["a.mp4"], hashes["c.mp4"]) > 10);
}

#[test]
fn a_video_with_a_unique_length_never_needs_a_thumbnail() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4", "unique.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
            library_video("unique.mp4", "unique.mp4"),
        ])
        .unwrap();

    save_duration(store.as_ref(), inserted[0].id, 10_000);
    save_duration(store.as_ref(), inserted[1].id, 10_200);
    save_duration(store.as_ref(), inserted[2].id, 60_000);

    let requested = Arc::new(Mutex::new(Vec::new()));
    let requested_sink = Arc::clone(&requested);
    let thumbnails = FakeThumbnails::new(
        move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
            requested_sink
                .lock()
                .unwrap()
                .push(record.file_name.clone());
            Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
        },
    );
    let fingerprinter = FakeFingerprinter::new(|_path: &Path| Some(0));

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions::default(),
        &thumbnails,
        &fingerprinter,
        &FakeReader::new(|_path: &Path| Ok(None)),
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(*requested.lock().unwrap(), ["a.mp4", "b.mp4"]);
    assert_eq!(result.fingerprinted_count, 2);

    let group = result.groups.first().expect("应有一个分组");
    assert_eq!(result.groups.len(), 1);
    assert!(group.items.iter().all(|item| item.visual_hash.is_some()));
}

#[test]
fn pictures_are_not_hashed_when_the_option_is_off() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
        ])
        .unwrap();

    for record in &inserted {
        save_duration(store.as_ref(), record.id, 10_000);
    }

    let requested = Arc::new(Mutex::new(Vec::new()));
    let requested_sink = Arc::clone(&requested);
    let thumbnails = FakeThumbnails::new(
        move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
            requested_sink
                .lock()
                .unwrap()
                .push(record.file_name.clone());
            Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
        },
    );
    let fingerprinter = FakeFingerprinter::new(|_path: &Path| Some(0));
    let progress_values = Arc::new(Mutex::new(Vec::new()));
    let progress_sink = Arc::clone(&progress_values);
    let progress = move |value: DuplicateScanProgress| {
        progress_sink.lock().unwrap().push(value);
    };

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions {
            compare_thumbnails: false,
            ..Default::default()
        },
        &thumbnails,
        &fingerprinter,
        &FakeReader::new(|_path: &Path| Ok(None)),
        None,
        Some(&progress),
        &CancelToken::new(),
    )
    .unwrap();

    assert!(!result.compared_thumbnails);
    assert!(requested.lock().unwrap().is_empty());
    assert_eq!(result.fingerprinted_count, 0);
    assert_eq!(result.groups.len(), 1);
    assert!(
        result.groups[0]
            .items
            .iter()
            .all(|item| item.visual_hash.is_none())
    );
    assert!(
        progress_values
            .lock()
            .unwrap()
            .iter()
            .all(|value| value.stage != DuplicateScanStage::ComparingThumbnails)
    );
}

#[test]
fn videos_without_thumbnails_are_reported_as_unknown_picture() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4", "c.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
            library_video("c.mp4", "c.mp4"),
        ])
        .unwrap();

    save_duration(store.as_ref(), inserted[0].id, 10_000);
    save_duration(store.as_ref(), inserted[1].id, 10_100);
    save_duration(store.as_ref(), inserted[2].id, 10_150);

    let thumbnails = FakeThumbnails::new(
        |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
            if record.file_name == "c.mp4" {
                None
            } else {
                Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
            }
        },
    );
    let fingerprinter = FakeFingerprinter::new(|_path: &Path| Some(0));

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions::default(),
        &thumbnails,
        &fingerprinter,
        &FakeReader::new(|_path: &Path| Ok(None)),
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert!(result.compared_thumbnails);
    assert_eq!(result.fingerprinted_count, 2);
    assert_eq!(result.fingerprint_missing_count, 1);
    assert_eq!(result.groups.len(), 2);

    let same_picture = &result.groups[0];
    assert_eq!(
        same_picture.visual_kind,
        DuplicateGroupVisualKind::SamePicture
    );
    assert_eq!(file_names(same_picture), ["a.mp4", "b.mp4"]);

    let unknown = &result.groups[1];
    assert_eq!(unknown.visual_kind, DuplicateGroupVisualKind::SinglePicture);
    assert_eq!(unknown.items.len(), 1);
    assert_eq!(unknown.items[0].record.file_name, "c.mp4");
    assert!(unknown.items[0].visual_hash.is_none());
}

#[test]
fn picture_tolerance_option_controls_visual_grouping_and_is_reported() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
        ])
        .unwrap();
    for record in &inserted {
        save_duration(store.as_ref(), record.id, 10_000);
    }

    let thumbnails = FakeThumbnails::new(
        |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
            Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
        },
    );
    // 0 与 0x7 相差 3 位，相似度 95%。
    let fingerprinter = FakeFingerprinter::new(|path: &Path| {
        if path.to_string_lossy().contains("b.mp4") {
            Some(0x7)
        } else {
            Some(0)
        }
    });
    let reader = FakeReader::new(|_path: &Path| Ok(None));

    let exact = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions {
            picture_tolerance_percent: 100,
            ..Default::default()
        },
        &thumbnails,
        &fingerprinter,
        &reader,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(exact.picture_tolerance_percent, 100);
    assert_eq!(exact.groups.len(), 2);
    assert!(
        exact
            .groups
            .iter()
            .all(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
    );

    let near = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions {
            picture_tolerance_percent: 95,
            ..Default::default()
        },
        &thumbnails,
        &fingerprinter,
        &reader,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(near.picture_tolerance_percent, 95);
    assert_eq!(near.groups.len(), 1);
    assert_eq!(
        near.groups[0].visual_kind,
        DuplicateGroupVisualKind::SamePicture
    );
    assert_eq!(file_names(&near.groups[0]), ["a.mp4", "b.mp4"]);
}
