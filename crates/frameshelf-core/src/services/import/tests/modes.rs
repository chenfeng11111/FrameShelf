use super::*;

#[test]
fn copy_mode_preserves_folder_structure_and_timestamps() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let timestamp = utc_time(2024, 4, 5, 6, 7, 8);
    let next_day = timestamp + Duration::from_secs(86_400);
    let source_folder = workspace_path(&workspace, "来源");
    let first_source = create_file(&workspace, r"来源\旅行\a.jpg", b"image-a", Some(timestamp));
    let second_source = create_file(
        &workspace,
        r"来源\旅行\sub\b.mp4",
        &[1, 2, 3, 4, 5],
        Some(next_day),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Copy,
            target_folder: Some("导入".to_string()),
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 2);
    assert_eq!(result.skipped_count, 0);
    assert_eq!(result.failed_count, 0);
    assert!(result.errors.is_empty());

    let records = query_all(store.as_ref());
    assert_eq!(records.len(), 2);

    let first = records
        .iter()
        .find(|record| record.file_name == "a.jpg")
        .unwrap();
    assert_eq!(first.location_kind, MediaLocationKind::Library);
    assert_eq!(
        first.stored_path,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("a.jpg")
            .to_string_lossy()
    );
    assert_eq!(
        first.folder,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .to_string_lossy()
    );

    let second = records
        .iter()
        .find(|record| record.file_name == "b.mp4")
        .unwrap();
    assert_eq!(
        second.stored_path,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("sub")
            .join("b.mp4")
            .to_string_lossy()
    );
    assert_eq!(
        second.folder,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("sub")
            .to_string_lossy()
    );
    assert_eq!(second.kind, MediaKind::Video);

    let first_target = first.resolve_path(library.root_path()).unwrap();
    let second_target = second.resolve_path(library.root_path()).unwrap();

    assert!(first_target.is_file());
    assert!(second_target.is_file());
    assert_eq!(read_string(&first_target), "image-a");
    assert_eq!(fs::read(&second_target).unwrap(), vec![1, 2, 3, 4, 5]);
    assert_eq!(
        modified_second(&first_target),
        modified_second(&first_source)
    );
    assert_eq!(
        modified_second(&second_target),
        modified_second(&second_source)
    );
    assert_eq!(
        modified_second(&first_target),
        epoch_second_floor(timestamp)
    );
    assert_eq!(
        modified_second(&second_target),
        epoch_second_floor(next_day)
    );
    assert!(first_source.is_file());
    assert!(second_source.is_file());
}

#[test]
fn reference_mode_copies_nothing_and_stores_absolute_paths() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source = create_file(
        &workspace,
        r"外部\ref.jpg",
        b"referenced",
        Some(utc_time(2024, 1, 2, 3, 4, 5)),
    );
    let source_text = path_text(&source);

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![source_text.clone()],
            mode: ImportMode::Reference,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);

    let record = single_record(store.as_ref());
    assert_eq!(record.location_kind, MediaLocationKind::Referenced);
    assert_eq!(record.stored_path, source_text);
    assert_eq!(
        record.folder,
        path_text(Path::new(&source_text).parent().unwrap())
    );
    assert_eq!(record.resolve_path(library.root_path()).unwrap(), source);
    assert!(!Path::new(library.root_path()).join("ref.jpg").exists());
    assert!(media_files(&library).is_empty());
}

fn source_inside_library_is_registered_without_copying(mode: ImportMode) {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source = create_file(
        &workspace,
        r"Library\子目录\inside.jpg",
        b"inside",
        Some(utc_time(2024, 2, 3, 4, 5, 6)),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode,
            target_folder: Some("导入".to_string()),
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);

    let record = single_record(store.as_ref());
    assert_eq!(record.location_kind, MediaLocationKind::Library);
    assert_eq!(
        record.stored_path,
        Path::new("子目录").join("inside.jpg").to_string_lossy()
    );
    assert_eq!(record.folder, "子目录");
    assert!(source.is_file());
    assert_eq!(media_files(&library).len(), 1);
}

#[test]
fn source_inside_library_is_registered_without_copying_copy() {
    source_inside_library_is_registered_without_copying(ImportMode::Copy);
}

#[test]
fn source_inside_library_is_registered_without_copying_reference() {
    source_inside_library_is_registered_without_copying(ImportMode::Reference);
}

#[test]
fn source_inside_library_is_registered_without_copying_move() {
    source_inside_library_is_registered_without_copying(ImportMode::Move);
}
