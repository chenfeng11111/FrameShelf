use super::*;

#[test]
fn progress_is_reported_for_every_file() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    create_file(&workspace, r"来源\a.jpg", b"12345", None);
    create_file(&workspace, r"来源\b.jpg", b"1234567890", None);

    let values: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
    let report = |progress: ImportProgress| values.borrow_mut().push(progress);

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&workspace_path(&workspace, "来源"))],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        Some(&report),
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 2);

    let values = values.borrow();
    assert_eq!(values.len(), 2);

    let last = values.last().unwrap();
    assert_eq!(last.processed_files, 2);
    assert_eq!(last.total_files, 2);
    assert_eq!(last.total_bytes, 15);
    assert_eq!(last.copied_bytes, 15);
    assert_eq!(values[0].processed_files, 1);
    assert!(
        last.current_file
            .as_deref()
            .is_some_and(|name| !name.is_empty())
    );
}

#[test]
fn reference_mode_reports_zero_total_bytes() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);
    let source = create_file(&workspace, r"外部\a.jpg", b"abc", None);

    let values: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
    let report = |progress: ImportProgress| values.borrow_mut().push(progress);

    import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Reference,
            target_folder: None,
            recursive: true,
        },
        Some(&report),
        &CancelToken::new(),
    )
    .unwrap();

    let values = values.borrow();
    let last = values.last().unwrap();
    assert_eq!(last.total_bytes, 0);
    assert_eq!(last.copied_bytes, 0);
    assert_eq!(last.total_files, 1);
}

#[test]
fn cancellation_keeps_already_imported_items() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    create_file(&workspace, r"来源\a.jpg", b"aaaaa", None);
    create_file(&workspace, r"来源\b.jpg", b"bbbbb", None);

    let cancel = CancelToken::new();
    let reports: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
    let report = |progress: ImportProgress| {
        reports.borrow_mut().push(progress);
        cancel.cancel();
    };

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&workspace_path(&workspace, "来源"))],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        Some(&report),
        &cancel,
    );

    assert!(matches!(result, Err(Error::Cancelled)));

    let records = query_all(store.as_ref());
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.file_name, "a.jpg");
    assert!(record.resolve_path(library.root_path()).unwrap().is_file());
    assert_eq!(reports.borrow().len(), 1);
    assert!(
        !Path::new(library.root_path())
            .join("来源")
            .join("b.jpg")
            .exists()
    );
    assert!(workspace_path(&workspace, r"来源\a.jpg").is_file());
    assert!(workspace_path(&workspace, r"来源\b.jpg").is_file());
}
