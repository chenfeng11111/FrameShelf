use super::*;

#[test]
fn unsupported_files_and_data_directory_content_are_ignored() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source_folder = workspace_path(&workspace, "来源");
    create_file(&workspace, r"来源\picture.jpg", b"picture", None);
    create_file(&workspace, r"来源\notes.txt", b"notes", None);
    create_file(&workspace, r"来源\.frameshelf\hidden.jpg", b"hidden", None);

    let candidates =
        enumerate_candidates(&[path_text(&source_folder)], true, &CancelToken::new()).unwrap();

    assert_eq!(
        candidates
            .iter()
            .map(|item| item.file_name.as_str())
            .collect::<Vec<_>>(),
        vec!["picture.jpg"]
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    assert_eq!(query_all(store.as_ref()).len(), 1);
    assert!(!media_files(&library).iter().any(|path| {
        path_text(path)
            .to_ascii_lowercase()
            .contains(Library::DATA_DIRECTORY_NAME)
    }));
    assert!(
        !Path::new(library.root_path())
            .join(".frameshelf")
            .join("hidden.jpg")
            .exists()
    );
}

#[test]
fn enumerate_candidates_keeps_source_order_deduplicates_and_skips_missing_paths() {
    let workspace = tempfile::tempdir().unwrap();
    create_file(&workspace, r"集合一\b.jpg", b"b", None);
    create_file(&workspace, r"集合一\a.jpg", b"a", None);
    let nested = create_file(&workspace, r"集合一\子\c.png", b"c", None);
    create_file(&workspace, r"集合一\skip.txt", b"skip", None);

    let candidates = enumerate_candidates(
        &[
            path_text(&workspace_path(&workspace, "集合一")),
            path_text(&nested),
            path_text(&workspace_path(&workspace, "不存在")),
            path_text(&workspace_path(&workspace, r"集合一\skip.txt")),
        ],
        true,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(
        candidates
            .iter()
            .map(|item| item.file_name.as_str())
            .collect::<Vec<_>>(),
        vec!["a.jpg", "b.jpg", "c.png"]
    );
}

#[test]
fn pre_cancelled_token_throws() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);
    let source = create_file(&workspace, r"来源\a.jpg", b"a", None);

    let cancel = CancelToken::new();
    cancel.cancel();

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
        &cancel,
    );

    assert!(matches!(result, Err(Error::Cancelled)));
}

#[test]
fn non_recursive_scan_skips_subdirectories() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source_folder = workspace_path(&workspace, "来源");
    create_file(&workspace, r"来源\top.jpg", b"top", None);
    create_file(&workspace, r"来源\sub\nested.jpg", b"nested", None);

    let shallow =
        enumerate_candidates(&[path_text(&source_folder)], false, &CancelToken::new()).unwrap();
    assert_eq!(
        shallow
            .iter()
            .map(|item| item.file_name.as_str())
            .collect::<Vec<_>>(),
        vec!["top.jpg"]
    );

    let deep =
        enumerate_candidates(&[path_text(&source_folder)], true, &CancelToken::new()).unwrap();
    assert_eq!(
        deep.iter()
            .map(|item| item.file_name.as_str())
            .collect::<Vec<_>>(),
        vec!["nested.jpg", "top.jpg"]
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: false,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    let record = single_record(store.as_ref());
    assert_eq!(record.file_name, "top.jpg");
    assert!(
        !Path::new(library.root_path())
            .join("来源")
            .join("sub")
            .join("nested.jpg")
            .exists()
    );
}

#[test]
fn direct_file_inside_data_directory_is_excluded() {
    let workspace = tempfile::tempdir().unwrap();
    let hidden = create_file(&workspace, r"来源\.frameshelf\hidden.jpg", b"hidden", None);
    let upper = create_file(&workspace, r"来源\.FrameShelf\upper.jpg", b"upper", None);

    let candidates = enumerate_candidates(
        &[path_text(&hidden), path_text(&upper)],
        true,
        &CancelToken::new(),
    )
    .unwrap();

    assert!(candidates.is_empty());
}

#[test]
fn cancelled_enumeration_returns_cancelled_error() {
    let workspace = tempfile::tempdir().unwrap();
    let source = create_file(&workspace, r"来源\a.jpg", b"a", None);
    let cancel = CancelToken::new();
    cancel.cancel();

    let result = enumerate_candidates(&[path_text(&source)], true, &cancel);

    assert!(matches!(result, Err(Error::Cancelled)));
}
