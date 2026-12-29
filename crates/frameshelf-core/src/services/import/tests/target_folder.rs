use super::*;

#[test]
fn same_named_sources_in_one_import_are_renamed_sequentially() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let first = create_file(
        &workspace,
        r"集合一\a.jpg",
        b"first",
        Some(utc_time(2024, 1, 1, 0, 0, 0)),
    );
    let second = create_file(
        &workspace,
        r"集合二\a.jpg",
        b"second",
        Some(utc_time(2024, 1, 2, 0, 0, 0)),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&first), path_text(&second)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 2);

    let records = query_all(store.as_ref());
    assert_eq!(records.len(), 2);
    assert!(records.iter().any(|record| record.stored_path == "a.jpg"));
    assert!(
        records
            .iter()
            .any(|record| record.stored_path == "a (1).jpg")
    );
    assert_eq!(
        read_string(&Path::new(library.root_path()).join("a.jpg")),
        "first"
    );
    assert_eq!(
        read_string(&Path::new(library.root_path()).join("a (1).jpg")),
        "second"
    );
}

#[test]
fn imports_are_written_in_batches_when_exceeding_batch_size() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source_folder = workspace_path(&workspace, "批量");
    fs::create_dir_all(&source_folder).unwrap();
    let count = BATCH_SIZE + 5;

    for index in 0..count {
        create_file(
            &workspace,
            &format!(r"批量\{index:03}.jpg"),
            format!("content-{index}").as_bytes(),
            None,
        );
    }

    let reports: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
    let report = |progress: ImportProgress| reports.borrow_mut().push(progress);

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        Some(&report),
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, count as i32);
    assert_eq!(result.skipped_count, 0);
    assert_eq!(result.failed_count, 0);
    assert_eq!(query_all(store.as_ref()).len(), count);
    assert_eq!(media_files(&library).len(), count);

    let reports = reports.borrow();
    assert_eq!(reports.len(), count);
    let last = reports.last().unwrap();
    assert_eq!(last.processed_files, count as i32);
    assert_eq!(last.total_files, count as i32);
}

#[test]
fn target_folder_ignores_blank_and_dot_segments() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source = create_file(&workspace, r"来源\a.jpg", b"content", None);
    let request = ImportRequest {
        source_paths: vec![path_text(&source)],
        mode: ImportMode::Copy,
        target_folder: Some(r"导入\.\旅行\..\相册".to_string()),
        recursive: true,
    };

    let result = import(
        &library,
        store.as_ref(),
        &request,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    let record = single_record(store.as_ref());
    assert_eq!(
        record.stored_path,
        Path::new("导入")
            .join("旅行")
            .join("相册")
            .join("a.jpg")
            .to_string_lossy()
    );

    // 空白目标文件夹回退到资源库根目录。
    let second_source = create_file(&workspace, r"来源\b.jpg", b"content-b", None);
    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&second_source)],
            mode: ImportMode::Copy,
            target_folder: Some("   ".to_string()),
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    let records = query_all(store.as_ref());
    assert!(records.iter().any(|record| record.stored_path == "b.jpg"));
}

#[test]
fn target_folder_inside_the_data_directory_is_rejected() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);
    let source = create_file(&workspace, r"来源\a.jpg", b"image-a", None);

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: Some(r"导入\.frameshelf".to_string()),
            recursive: true,
        },
        None,
        &CancelToken::new(),
    );

    assert!(matches!(result, Err(Error::Invalid(_))), "{result:?}");
    assert!(media_files(&library).is_empty());
}
