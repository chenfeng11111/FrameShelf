use super::*;

#[test]
fn identical_existing_target_is_registered_without_copying() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
    let source = create_file(&workspace, r"来源\a.jpg", b"same-content", Some(timestamp));
    let existing_target = create_file(
        &workspace,
        r"Library\a.jpg",
        b"same-content",
        Some(timestamp),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    assert_eq!(result.skipped_count, 0);

    let record = single_record(store.as_ref());
    assert_eq!(record.stored_path, "a.jpg");
    assert!(existing_target.is_file());
    assert_eq!(media_files(&library).len(), 1);
}

#[test]
fn different_existing_target_is_renamed() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let old_timestamp = utc_time(2020, 1, 1, 0, 0, 0);
    let source = create_file(
        &workspace,
        r"来源\a.jpg",
        b"new-content",
        Some(utc_time(2024, 1, 1, 0, 0, 0)),
    );
    let existing = create_file(
        &workspace,
        r"Library\a.jpg",
        b"old-content",
        Some(old_timestamp),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);

    let record = single_record(store.as_ref());
    assert_eq!(record.stored_path, "a (1).jpg");

    let renamed = Path::new(library.root_path()).join("a (1).jpg");
    assert!(renamed.is_file());
    assert_eq!(read_string(&renamed), "new-content");
    assert_eq!(read_string(&existing), "old-content");
    assert_eq!(media_files(&library).len(), 2);
}

#[test]
fn importing_the_same_source_twice_skips_the_second_import() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source = create_file(
        &workspace,
        r"来源\a.jpg",
        b"content",
        Some(utc_time(2024, 1, 1, 0, 0, 0)),
    );
    let request = ImportRequest {
        source_paths: vec![path_text(&source)],
        mode: ImportMode::Copy,
        target_folder: None,
        recursive: true,
    };

    let first = import(
        &library,
        store.as_ref(),
        &request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    let second = import(
        &library,
        store.as_ref(),
        &request,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(first.imported_count, 1);
    assert_eq!(second.imported_count, 0);
    assert_eq!(second.skipped_count, 1);
    assert_eq!(second.failed_count, 0);
    assert_eq!(query_all(store.as_ref()).len(), 1);
    assert_eq!(media_files(&library).len(), 1);
}

#[test]
fn same_size_and_time_but_different_content_is_not_treated_as_identical() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
    let source = create_file(&workspace, r"来源\a.jpg", b"AAAA", Some(timestamp));
    let existing = create_file(&workspace, r"Library\a.jpg", b"BBBB", Some(timestamp));

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    // 大小与修改时间相同但内容不同：必须按重名冲突处理，不能跳过传输。
    assert_eq!(result.imported_count, 1);
    let record = single_record(store.as_ref());
    assert_eq!(record.stored_path, "a (1).jpg");
    assert_eq!(
        read_string(&Path::new(library.root_path()).join("a (1).jpg")),
        "AAAA"
    );
    assert_eq!(read_string(&existing), "BBBB");
}

#[test]
fn same_content_with_different_sub_second_time_is_not_treated_as_identical() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
    let source = create_file(
        &workspace,
        r"来源\a.jpg",
        b"same-content",
        Some(timestamp + Duration::from_millis(300)),
    );
    let existing = create_file(
        &workspace,
        r"Library\a.jpg",
        b"same-content",
        Some(timestamp),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    // 同一秒内但时间戳不同：不能只凭“截断到秒”认定为相同文件。
    assert_eq!(result.imported_count, 1);
    let record = single_record(store.as_ref());
    assert_eq!(record.stored_path, "a (1).jpg");
    assert_eq!(read_string(&existing), "same-content");
}
