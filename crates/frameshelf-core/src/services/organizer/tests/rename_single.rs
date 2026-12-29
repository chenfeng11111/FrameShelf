use super::*;

#[test]
fn rename_renames_the_file_and_updates_the_record() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let source = create_file(&workspace, "Library/照片/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
        .unwrap();

    let renamed_path = rename_media(
        &library_model,
        store.as_ref(),
        &inserted[0],
        "  新名字  ",
        &cancel,
    )
    .unwrap();

    assert_eq!(renamed_path, join_path(&["照片", "新名字.jpg"]));
    assert!(!source.exists());
    assert_eq!(
        fs::read_to_string(
            Path::new(library_model.root_path())
                .join("照片")
                .join("新名字.jpg")
        )
        .unwrap(),
        "content"
    );

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, inserted[0].id);
    assert_eq!(records[0].stored_path, join_path(&["照片", "新名字.jpg"]));
    assert_eq!(records[0].folder, "照片");
    assert_eq!(records[0].file_name, "新名字.jpg");
}

#[test]
fn rename_keeps_the_extension_when_the_name_contains_dots() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/photo.2024.jpg", "content");
    let inserted = store
        .add_media(&[library_record(
            &join_path(&["旅行", "photo.2024.jpg"]),
            "photo.2024.jpg",
        )])
        .unwrap();

    let renamed_path = rename_media(
        &library_model,
        store.as_ref(),
        &inserted[0],
        "summer",
        &cancel,
    )
    .unwrap();

    assert_eq!(renamed_path, join_path(&["旅行", "summer.jpg"]));
    assert!(
        Path::new(library_model.root_path())
            .join("旅行")
            .join("summer.jpg")
            .is_file()
    );
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
        "summer.jpg"
    );
}

#[test]
fn rename_can_change_only_the_case() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    let renamed_path =
        rename_media(&library_model, store.as_ref(), &inserted[0], "A", &cancel).unwrap();

    assert_eq!(renamed_path, "A.jpg");
    assert!(Path::new(library_model.root_path()).join("A.jpg").is_file());
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
        "A.jpg"
    );
}

#[test]
fn rename_with_the_same_name_changes_nothing() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let source = create_file(&workspace, "Library/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    let renamed_path =
        rename_media(&library_model, store.as_ref(), &inserted[0], "a", &cancel).unwrap();

    assert_eq!(renamed_path, "a.jpg");
    assert!(source.is_file());
}

#[test]
fn rename_rejects_referenced_files() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
    let inserted = store
        .add_media(&[referenced_record(&referenced_path)])
        .unwrap();

    assert_invalid_contains(
        rename_media(
            &library_model,
            store.as_ref(),
            &inserted[0],
            "renamed",
            &cancel,
        ),
        "外部引用",
    );
    assert!(referenced_path.is_file());
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
        referenced_path.to_string_lossy().into_owned()
    );
}

#[test]
fn rename_rejects_an_existing_target() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let source = create_file(&workspace, "Library/a.jpg", "a");
    create_file(&workspace, "Library/b.jpg", "b");
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    assert_invalid_message(
        rename_media(&library_model, store.as_ref(), &inserted[0], "b", &cancel),
        "文件“b.jpg”已存在。",
    );
    assert!(source.is_file());
    assert_eq!(
        fs::read_to_string(Path::new(library_model.root_path()).join("b.jpg")).unwrap(),
        "b"
    );
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
        "a.jpg"
    );
}

#[test]
fn rename_rejects_an_existing_directory_with_the_target_file_name() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/a.jpg", "a");
    fs::create_dir_all(Path::new(library_model.root_path()).join("b.jpg")).unwrap();
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    assert_invalid_message(
        rename_media(&library_model, store.as_ref(), &inserted[0], "b", &cancel),
        "文件夹“b.jpg”已存在。",
    );
    assert!(Path::new(library_model.root_path()).join("a.jpg").is_file());
}

#[test]
fn rename_rejects_invalid_names() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let source = create_file(&workspace, "Library/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();

    for name in [
        "", "   ", "a\\b", "a/b", "a:b", "a?b", "..", ".", "末尾.", "CON", "nul",
    ] {
        assert_invalid(rename_media(
            &library_model,
            store.as_ref(),
            &inserted[0],
            name,
            &cancel,
        ));
        assert!(source.is_file());
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
            "a.jpg"
        );
    }
}

#[test]
fn rename_reports_missing_files() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let inserted = store
        .add_media(&[library_record("gone.jpg", "gone.jpg")])
        .unwrap();

    assert_not_found_contains(
        rename_media(
            &library_model,
            store.as_ref(),
            &inserted[0],
            "renamed",
            &cancel,
        ),
        "gone.jpg",
    );
}

#[test]
fn rename_rolls_the_file_back_when_the_record_cannot_be_updated() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    // 第二条记录已经占用了目标路径，因此第一条记录的数据库更新会失败。
    let source = create_file(&workspace, "Library/a.jpg", "moving");
    let inserted = store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
        ])
        .unwrap();

    assert_other_contains(
        rename_media(&library_model, store.as_ref(), &inserted[0], "b", &cancel),
        "记录更新失败",
    );
    assert!(source.is_file());
    assert!(!Path::new(library_model.root_path()).join("b.jpg").exists());

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let record = records
        .iter()
        .find(|record| record.id == inserted[0].id)
        .unwrap();
    assert_eq!(record.file_name, "a.jpg");
    assert_eq!(record.stored_path, "a.jpg");
}

#[test]
fn rename_checks_cancellation_before_validation() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();
    cancel.cancel();

    assert!(matches!(
        rename_media(&library_model, store.as_ref(), &inserted[0], "", &cancel),
        Err(Error::Cancelled)
    ));
}
