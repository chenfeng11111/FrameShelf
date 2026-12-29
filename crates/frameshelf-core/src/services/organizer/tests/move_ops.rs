use super::*;

#[test]
fn move_moves_the_file_and_updates_the_record() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let source = create_file(&workspace, "Library/照片/a.jpg", "content");
    create_file(&workspace, "Library/旅行/placeholder.txt", "");
    let inserted = store
        .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        Some("旅行"),
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 1);
    assert_eq!(result.skipped_count, 0);
    assert_eq!(result.failed_count, 0);
    assert!(result.errors.is_empty());
    assert!(!source.exists());
    assert_eq!(
        fs::read_to_string(
            Path::new(library_model.root_path())
                .join("旅行")
                .join("a.jpg")
        )
        .unwrap(),
        "content"
    );

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].stored_path, join_path(&["旅行", "a.jpg"]));
    assert_eq!(records[0].folder, "旅行");
    assert_eq!(records[0].id, inserted[0].id);
}

#[test]
fn move_to_root_uses_the_library_root() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        None,
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 1);
    assert!(Path::new(library_model.root_path()).join("a.jpg").is_file());

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].stored_path, "a.jpg");
    assert_eq!(records[0].folder, "");
}

#[test]
fn move_renames_when_the_target_name_is_taken() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "moving");
    create_file(&workspace, "Library/旅行/a.jpg", "existing");
    let inserted = store
        .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        Some("旅行"),
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 1);
    let target_directory = Path::new(library_model.root_path()).join("旅行");
    assert_eq!(
        fs::read_to_string(target_directory.join("a.jpg")).unwrap(),
        "existing"
    );
    assert_eq!(
        fs::read_to_string(target_directory.join("a (1).jpg")).unwrap(),
        "moving"
    );

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].stored_path, join_path(&["旅行", "a (1).jpg"]));
}

#[test]
fn move_skips_multiple_taken_names() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "moving");
    create_file(&workspace, "Library/旅行/a.jpg", "one");
    create_file(&workspace, "Library/旅行/a (1).jpg", "two");
    let inserted = store
        .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        Some("旅行"),
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 1);
    let target_directory = Path::new(library_model.root_path()).join("旅行");
    assert_eq!(
        fs::read_to_string(target_directory.join("a (2).jpg")).unwrap(),
        "moving"
    );
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
        join_path(&["旅行", "a (2).jpg"])
    );
}

#[test]
fn move_skips_referenced_files_and_files_already_in_the_target() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
    create_file(&workspace, "Library/旅行/b.jpg", "already there");

    let inserted = store
        .add_media(&[
            referenced_record(&referenced_path),
            library_record(&join_path(&["旅行", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        Some("旅行"),
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 0);
    assert_eq!(result.skipped_count, 2);
    assert!(referenced_path.is_file());

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let referenced = records
        .iter()
        .find(|record| record.location_kind == MediaLocationKind::Referenced)
        .unwrap();
    assert_eq!(
        referenced.stored_path,
        referenced_path.to_string_lossy().into_owned()
    );
    let library_item = records
        .iter()
        .find(|record| record.location_kind == MediaLocationKind::Library)
        .unwrap();
    assert_eq!(library_item.stored_path, join_path(&["旅行", "b.jpg"]));
}

#[test]
fn move_reports_missing_files() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let inserted = store
        .add_media(&[library_record(
            &join_path(&["照片", "gone.jpg"]),
            "gone.jpg",
        )])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        None,
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 0);
    assert_eq!(result.failed_count, 1);
    assert_eq!(result.skipped_count, 0);
    assert_eq!(result.errors, vec!["gone.jpg：文件不存在。"]);
}

#[test]
fn move_rolls_the_file_back_when_the_record_cannot_be_updated() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    // 第二条记录已经占用了目标路径，因此第一条记录的数据库更新会失败。
    create_file(&workspace, "Library/照片/a.jpg", "moving");
    let inserted = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            library_record("a.jpg", "a.jpg"),
        ])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted[..1],
        None,
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 0);
    assert_eq!(result.failed_count, 1);
    assert_eq!(result.errors.len(), 1);
    let root = Path::new(library_model.root_path());
    assert!(root.join("照片").join("a.jpg").is_file());
    assert!(!root.join("a.jpg").exists());

    let query = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some("照片".to_string()),
        ..MediaQuery::default()
    };
    let records = store.query_media(&query).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].stored_path, join_path(&["照片", "a.jpg"]));
}

#[test]
fn move_rejects_targets_outside_the_library_or_missing_folders() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    assert_invalid_message(
        move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some(".."),
            None,
            &cancel,
        ),
        "目标文件夹不在资源库内。",
    );
    assert_invalid_message(
        move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some(Library::DATA_DIRECTORY_NAME),
            None,
            &cancel,
        ),
        "目标文件夹不在资源库内。",
    );
    assert!(matches!(
        move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some("不存在的文件夹"),
            None,
            &cancel,
        ),
        Err(Error::NotFound(message)) if message == "目标文件夹不存在。"
    ));
}

#[test]
fn move_counts_every_record_separately() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "a");
    create_file(&workspace, "Library/照片/b.jpg", "b");

    let inserted = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
            library_record(&join_path(&["照片", "gone.jpg"]), "gone.jpg"),
        ])
        .unwrap();

    let result = move_media(
        &library_model,
        store.as_ref(),
        &inserted,
        None,
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.moved_count, 2);
    assert_eq!(result.failed_count, 1);
    assert_eq!(result.skipped_count, 0);

    let root_query = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(String::new()),
        include_subfolders: false,
        ..MediaQuery::default()
    };
    assert_eq!(store.query_media(&root_query).unwrap().len(), 2);

    let folder_query = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some("照片".to_string()),
        ..MediaQuery::default()
    };
    assert_eq!(store.query_media(&folder_query).unwrap().len(), 1);
}

#[test]
fn move_reports_progress_for_every_file_including_skipped_ones() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "a");
    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
    fs::create_dir_all(Path::new(library_model.root_path()).join("旅行")).unwrap();

    let inserted = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            referenced_record(&referenced_path),
        ])
        .unwrap();

    let (result, values) = run_with_progress(|progress| {
        move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some("旅行"),
            Some(progress),
            &cancel,
        )
        .unwrap()
    });

    assert_eq!(result.moved_count, 1);
    assert_eq!(result.skipped_count, 1);
    // 外部引用的文件会被跳过，但仍计为已处理：这个数字表示列表中有多少
    // 已完成操作，而不是有多少被移动。
    assert_eq!(
        values,
        vec![
            MediaOperationProgress::new(2, 0),
            MediaOperationProgress::new(2, 1),
            MediaOperationProgress::new(2, 2),
        ]
    );
}

#[test]
fn move_progress_includes_failures_and_initial_cancel_reports_start_only() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let inserted = store
        .add_media(&[
            library_record(&join_path(&["照片", "gone.jpg"]), "gone.jpg"),
            library_record("a.jpg", "a.jpg"),
        ])
        .unwrap();

    let (result, values) = run_with_progress(|progress| {
        move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            None,
            Some(progress),
            &cancel,
        )
        .unwrap()
    });

    assert_eq!(result.failed_count, 1);
    assert_eq!(result.skipped_count, 1);
    assert_eq!(
        values,
        vec![
            MediaOperationProgress::new(2, 0),
            MediaOperationProgress::new(2, 1),
            MediaOperationProgress::new(2, 2),
        ]
    );

    let cancelled = CancelToken::new();
    cancelled.cancel();
    let (result, values) = run_with_progress(|progress| {
        move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            None,
            Some(progress),
            &cancelled,
        )
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(values, vec![MediaOperationProgress::new(2, 0)]);
}
