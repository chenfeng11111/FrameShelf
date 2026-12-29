use super::*;

#[test]
fn delete_folder_removes_the_folder_its_contents_and_the_records() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/旅行/2024/b.jpg", "b");
    create_file(&workspace, "Library/旅行/2024/笔记.txt", "not imported");
    create_file(&workspace, "Library/旅行2/c.jpg", "c");
    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

    let inserted = store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            library_record(&join_path(&["旅行", "2024", "gone.jpg"]), "gone.jpg"),
            library_record(&join_path(&["旅行2", "c.jpg"]), "c.jpg"),
            referenced_record(&referenced_path),
        ])
        .unwrap();

    let removed_thumbnail = create_file(
        &workspace,
        &format!(
            "Library/{}/{}/{}.jpg",
            Library::DATA_DIRECTORY_NAME,
            Library::THUMBNAIL_DIRECTORY_NAME,
            inserted[0].id
        ),
        "thumbnail",
    );
    let kept_thumbnail = create_file(
        &workspace,
        &format!(
            "Library/{}/{}/{}.jpg",
            Library::DATA_DIRECTORY_NAME,
            Library::THUMBNAIL_DIRECTORY_NAME,
            inserted[3].id
        ),
        "thumbnail",
    );

    let recycle_bin = RecordingRecycleBin::new();
    let removed_count = delete_folder(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        "旅行",
        &cancel,
    )
    .unwrap();

    assert_eq!(removed_count, 3);
    assert_eq!(
        recycle_bin.folders(),
        vec![Path::new(library_model.root_path()).join("旅行")]
    );

    // 该文件夹及其中的一切都不在了，包括从未导入过的文件。
    let root = Path::new(library_model.root_path());
    assert!(!root.join("旅行").exists());
    assert!(root.join("旅行2").join("c.jpg").is_file());
    assert!(referenced_path.is_file());
    assert!(!removed_thumbnail.exists());
    assert!(kept_thumbnail.is_file());

    let remaining = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(remaining.len(), 2);
    let paths: Vec<&str> = remaining
        .iter()
        .map(|record| record.stored_path.as_str())
        .collect();
    let c_path = join_path(&["旅行2", "c.jpg"]);
    let ref_path = referenced_path.to_string_lossy().into_owned();
    assert!(paths.contains(&c_path.as_str()));
    assert!(paths.contains(&ref_path.as_str()));
}

#[test]
fn delete_folder_keeps_the_records_when_the_folder_cannot_be_deleted() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::failing("文件正被占用。");

    assert_other_contains(
        delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            "旅行",
            &cancel,
        ),
        "文件正被占用。",
    );
    assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
    assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 1);
}

#[test]
fn delete_folder_rejects_the_library_root_and_folders_outside_the_library() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();
    let recycle_bin = RecordingRecycleBin::new();

    for folder in ["", "   ", ".", "..", Library::DATA_DIRECTORY_NAME] {
        assert_invalid(delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            folder,
            &cancel,
        ));
    }

    assert!(recycle_bin.folders().is_empty());
    let root = Path::new(library_model.root_path());
    assert!(root.is_dir());
    assert!(library_model.data_directory().is_dir());
}

#[test]
fn delete_folder_removes_the_records_when_the_folder_is_already_gone() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    // 「旅行」被手动移出了资源库：它的记录仍在，但文件夹已经不存在了。
    create_file(&workspace, "Library/旅行2/c.jpg", "c");
    let inserted = store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            library_record(&join_path(&["旅行2", "c.jpg"]), "c.jpg"),
        ])
        .unwrap();

    let removed_thumbnail = create_file(
        &workspace,
        &format!(
            "Library/{}/{}/{}.jpg",
            Library::DATA_DIRECTORY_NAME,
            Library::THUMBNAIL_DIRECTORY_NAME,
            inserted[0].id
        ),
        "thumbnail",
    );
    let kept_thumbnail = create_file(
        &workspace,
        &format!(
            "Library/{}/{}/{}.jpg",
            Library::DATA_DIRECTORY_NAME,
            Library::THUMBNAIL_DIRECTORY_NAME,
            inserted[2].id
        ),
        "thumbnail",
    );

    let recycle_bin = RecordingRecycleBin::new();
    let removed_count = delete_folder(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        "旅行",
        &cancel,
    )
    .unwrap();

    // 磁盘上已无内容可送往回收站，但记录和缩略图都已被清除。
    assert_eq!(removed_count, 2);
    assert!(recycle_bin.folders().is_empty());
    assert!(!removed_thumbnail.exists());
    assert!(kept_thumbnail.is_file());

    let remaining = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].stored_path, join_path(&["旅行2", "c.jpg"]));
}

#[test]
fn delete_folder_checks_cancellation_before_recycling() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();
    cancel.cancel();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::new();
    assert!(matches!(
        delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            "旅行",
            &cancel,
        ),
        Err(Error::Cancelled)
    ));
    assert!(recycle_bin.folders().is_empty());
    assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
    assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 1);
}

#[test]
fn delete_nested_folder_cascades_only_inside_it() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/旅行/2024/b.jpg", "b");
    store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::new();
    let removed_count = delete_folder(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        &join_path(&["旅行", "2024"]),
        &cancel,
    )
    .unwrap();

    assert_eq!(removed_count, 1);
    let root = Path::new(library_model.root_path());
    assert!(root.join("旅行").join("a.jpg").is_file());
    assert!(!root.join("旅行").join("2024").exists());
    let remaining = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].file_name, "a.jpg");
}

#[test]
fn delete_folder_wraps_cancelled_recycle_bin() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    let recycle_bin = RecordingRecycleBin::cancelled();

    assert!(matches!(
        delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            "旅行",
            &cancel,
        ),
        Err(Error::Cancelled)
    ));
}
