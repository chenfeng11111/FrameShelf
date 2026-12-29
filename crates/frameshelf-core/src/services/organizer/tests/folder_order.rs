use super::*;

#[test]
fn folder_order_pin_and_rename_preserve_position() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let root = Path::new(library_model.root_path());
    fs::create_dir_all(root.join("照片")).unwrap();
    fs::create_dir_all(root.join("旅行")).unwrap();
    fs::create_dir_all(root.join("相册")).unwrap();
    create_file(&workspace, "Library/照片/a.jpg", "a");
    let inserted = store
        .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    let initial = store.get_folder_order().unwrap();
    assert_eq!(initial.mode, FolderSortMode::Name);
    assert!(initial.folders.is_empty());

    let pinned = pin_first(&initial.folders, "照片").unwrap();
    let pinned = pin_first(&pinned, "旅行").unwrap();
    assert_eq!(pinned, vec!["旅行".to_string(), "照片".to_string()]);

    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: pinned,
        })
        .unwrap();

    let renamed = rename_folder(&library_model, store.as_ref(), "照片", "新照片", &cancel).unwrap();
    assert_eq!(renamed, "新照片");
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
        join_path(&["新照片", "a.jpg"])
    );

    let state = store.get_folder_order().unwrap();
    let updated = rename_in_order(&state.folders, "照片", &renamed).unwrap();
    store
        .save_folder_order(&FolderOrderState {
            mode: state.mode,
            folders: updated,
        })
        .unwrap();

    let after = store.get_folder_order().unwrap();
    assert_eq!(after.mode, FolderSortMode::Manual);
    assert_eq!(
        after.folders,
        vec!["旅行".to_string(), "新照片".to_string()]
    );
    assert_eq!(inserted.len(), 1);
}

#[test]
fn folder_order_delete_removes_entry_and_preserves_others() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let root = Path::new(library_model.root_path());
    fs::create_dir_all(root.join("照片")).unwrap();
    create_file(&workspace, "Library/旅行/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: vec!["旅行".to_string(), "照片".to_string()],
        })
        .unwrap();

    let recycle_bin = RecordingRecycleBin::new();
    delete_folder(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        "旅行",
        &cancel,
    )
    .unwrap();

    let state = store.get_folder_order().unwrap();
    let updated = remove_from_order(&state.folders, "旅行").unwrap();
    store
        .save_folder_order(&FolderOrderState {
            mode: state.mode,
            folders: updated,
        })
        .unwrap();

    let after = store.get_folder_order().unwrap();
    assert_eq!(after.mode, FolderSortMode::Manual);
    assert_eq!(after.folders, vec!["照片".to_string()]);
}
