use super::*;

#[test]
fn rename_folder_renames_the_folder_and_updates_the_records_inside_it() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/旅行/2024/b.jpg", "b");
    create_file(&workspace, "Library/旅行2/c.jpg", "c");
    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

    store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            library_record(&join_path(&["旅行2", "c.jpg"]), "c.jpg"),
            referenced_record(&referenced_path),
        ])
        .unwrap();

    let renamed_folder =
        rename_folder(&library_model, store.as_ref(), "旅行", "  相册  ", &cancel).unwrap();

    assert_eq!(renamed_folder, "相册");
    let root = Path::new(library_model.root_path());
    assert!(!root.join("旅行").exists());
    assert!(root.join("相册").join("a.jpg").is_file());
    assert!(root.join("相册").join("2024").join("b.jpg").is_file());
    assert!(root.join("旅行2").join("c.jpg").is_file());
    assert!(referenced_path.is_file());

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let direct = records
        .iter()
        .find(|record| record.file_name == "a.jpg")
        .unwrap();
    assert_eq!(direct.stored_path, join_path(&["相册", "a.jpg"]));
    assert_eq!(direct.folder, "相册");

    let nested = records
        .iter()
        .find(|record| record.file_name == "b.jpg")
        .unwrap();
    assert_eq!(nested.stored_path, join_path(&["相册", "2024", "b.jpg"]));
    assert_eq!(nested.folder, join_path(&["相册", "2024"]));

    // 名字只是以重命名后名称开头的文件夹，其记录保持不变。
    let sibling = records
        .iter()
        .find(|record| record.file_name == "c.jpg")
        .unwrap();
    assert_eq!(sibling.stored_path, join_path(&["旅行2", "c.jpg"]));

    let referenced = records
        .iter()
        .find(|record| record.location_kind == MediaLocationKind::Referenced)
        .unwrap();
    assert_eq!(
        referenced.stored_path,
        referenced_path.to_string_lossy().into_owned()
    );
}

#[test]
fn rename_folder_can_change_only_the_case() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/travel/a.jpg", "content");
    let inserted = store
        .add_media(&[library_record(&join_path(&["travel", "a.jpg"]), "a.jpg")])
        .unwrap();

    let renamed_folder =
        rename_folder(&library_model, store.as_ref(), "travel", "Travel", &cancel).unwrap();

    assert_eq!(renamed_folder, "Travel");
    let root = Path::new(library_model.root_path());
    let directory_names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(directory_names.iter().any(|name| name == "Travel"));

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].id, inserted[0].id);
    assert_eq!(records[0].stored_path, join_path(&["Travel", "a.jpg"]));
    assert_eq!(records[0].folder, "Travel");
}

#[test]
fn rename_folder_rejects_an_existing_target() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/相册/b.jpg", "b");

    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    assert_invalid_message(
        rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
        "文件夹“相册”已存在。",
    );

    let root = Path::new(library_model.root_path());
    assert!(root.join("旅行").is_dir());
    assert!(root.join("相册").join("b.jpg").is_file());
    assert_eq!(
        store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
        join_path(&["旅行", "a.jpg"])
    );
}

#[test]
fn rename_folder_rejects_an_existing_file_with_the_target_name() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/相册", "file");

    assert_invalid_message(
        rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
        "文件夹“相册”已存在。",
    );
    assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
}

#[test]
fn rename_folder_rejects_invalid_names() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "content");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    for name in ["", "   ", ".", "..", "a\\b", "a/b", "a:b", "末尾."] {
        assert_invalid(rename_folder(
            &library_model,
            store.as_ref(),
            "旅行",
            name,
            &cancel,
        ));
        assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
            join_path(&["旅行", "a.jpg"])
        );
    }
}

#[test]
fn rename_folder_rejects_the_library_root_and_folders_outside_the_library() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    for folder in ["", "   ", ".", "..", Library::DATA_DIRECTORY_NAME] {
        assert_invalid(rename_folder(
            &library_model,
            store.as_ref(),
            folder,
            "重命名",
            &cancel,
        ));
    }
}

#[test]
fn rename_folder_reports_missing_folders() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    assert!(matches!(
        rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
        Err(Error::NotFound(message)) if message == "文件夹“旅行”不存在。"
    ));
}

#[test]
fn rename_folder_rolls_the_folder_back_when_the_records_cannot_be_updated() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    // 目标文件夹只存在于数据库中，因此磁盘上的文件夹可以重命名，但它新记录的
    // 唯一路径已经被占用。
    let source = create_file(&workspace, "Library/旅行/a.jpg", "moving");
    let inserted = store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["相册", "a.jpg"]), "a.jpg"),
        ])
        .unwrap();

    assert_other_contains(
        rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
        "记录更新失败",
    );
    let root = Path::new(library_model.root_path());
    assert!(source.is_file());
    assert!(!root.join("相册").exists());

    let records = store.query_media(&MediaQuery::default()).unwrap();
    let record = records
        .iter()
        .find(|record| record.id == inserted[0].id)
        .unwrap();
    assert_eq!(record.stored_path, join_path(&["旅行", "a.jpg"]));
}

#[test]
fn rename_folder_updates_only_the_selected_nested_subtree() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/2024/a.jpg", "a");
    create_file(&workspace, "Library/旅行/2024x/b.jpg", "b");
    store
        .add_media(&[
            library_record(&join_path(&["旅行", "2024", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "2024x", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let renamed = rename_folder(
        &library_model,
        store.as_ref(),
        &join_path(&["旅行", "2024"]),
        "2025",
        &cancel,
    )
    .unwrap();

    assert_eq!(renamed, join_path(&["旅行", "2025"]));
    let records = store.query_media(&MediaQuery::default()).unwrap();
    let nested = records
        .iter()
        .find(|record| record.file_name == "a.jpg")
        .unwrap();
    assert_eq!(nested.stored_path, join_path(&["旅行", "2025", "a.jpg"]));
    let sibling = records
        .iter()
        .find(|record| record.file_name == "b.jpg")
        .unwrap();
    assert_eq!(sibling.stored_path, join_path(&["旅行", "2024x", "b.jpg"]));
}

#[test]
fn rename_folder_checks_cancellation_before_validation() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();
    cancel.cancel();

    assert!(matches!(
        rename_folder(&library_model, store.as_ref(), "", "", &cancel),
        Err(Error::Cancelled)
    ));
}

#[test]
fn rename_folder_clears_its_journal_after_success_and_after_rollback() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();
    let journal = pending_rename_path(&library_model);

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    // 目标文件夹“相册”只存在于数据库中：磁盘上可以改名，但记录的新路径已被占用。
    store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["相册", "a.jpg"]), "a.jpg"),
        ])
        .unwrap();

    rename_folder(&library_model, store.as_ref(), "旅行", "照片", &cancel).unwrap();
    assert!(!journal.exists());

    // 记录改写失败并恢复原名之后同样不留日志。
    assert_other_contains(
        rename_folder(&library_model, store.as_ref(), "照片", "相册", &cancel),
        "记录更新失败",
    );
    assert!(!journal.exists());
    assert!(!recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
}

/// 模拟“磁盘已改名、记录未改写”时留下的日志。
fn write_journal(library: &Library, old_folder: &str, new_folder: &str, phase: FolderRenamePhase) {
    write_pending_rename(
        library,
        &PendingFolderRename {
            old_folder: old_folder.to_string(),
            new_folder: new_folder.to_string(),
            phase,
            temporary_folder: None,
        },
    )
    .unwrap();
}

#[test]
fn pending_folder_rename_is_recovered_when_the_disk_rename_completed() {
    for phase in [FolderRenamePhase::Prepared, FolderRenamePhase::Renamed] {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);

        create_file(&workspace, "Library/旅行/2024/a.jpg", "a");
        store
            .add_media(&[library_record(
                &join_path(&["旅行", "2024", "a.jpg"]),
                "a.jpg",
            )])
            .unwrap();

        // 磁盘改名已完成，记录仍指向旧名。
        let root = Path::new(library_model.root_path());
        fs::rename(root.join("旅行"), root.join("相册")).unwrap();
        write_journal(&library_model, "旅行", "相册", phase);

        assert!(recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
        assert!(!pending_rename_path(&library_model).exists());

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(
            records[0].stored_path,
            join_path(&["相册", "2024", "a.jpg"])
        );
        assert_eq!(records[0].folder, join_path(&["相册", "2024"]));
    }
}

#[test]
fn pending_folder_rename_is_recovered_after_a_case_only_rename() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);

    create_file(&workspace, "Library/travel/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["travel", "a.jpg"]), "a.jpg")])
        .unwrap();

    let root = Path::new(library_model.root_path());
    move_directory(&root.join("travel"), &root.join("Travel")).unwrap();
    write_journal(
        &library_model,
        "travel",
        "Travel",
        FolderRenamePhase::Prepared,
    );

    assert!(recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].stored_path, join_path(&["Travel", "a.jpg"]));
}

#[test]
fn pending_folder_rename_in_renamed_phase_survives_a_recreated_old_folder() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    let root = Path::new(library_model.root_path());
    fs::rename(root.join("旅行"), root.join("相册")).unwrap();
    // 改名之后别处又建了一个同名文件夹：日志已进入“已改名”阶段，记录仍应改写。
    fs::create_dir(root.join("旅行")).unwrap();
    write_journal(&library_model, "旅行", "相册", FolderRenamePhase::Renamed);

    assert!(recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].stored_path, join_path(&["相册", "a.jpg"]));
}

#[test]
fn pending_folder_rename_is_dropped_when_the_disk_rename_did_not_happen() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    // 日志刚写好就崩溃：磁盘上仍是旧名，记录无需改动。
    write_journal(&library_model, "旅行", "相册", FolderRenamePhase::Prepared);

    assert!(!recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
    assert!(!pending_rename_path(&library_model).exists());
    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].stored_path, join_path(&["旅行", "a.jpg"]));
}

#[test]
fn tampered_pending_folder_rename_is_dropped_without_touching_records() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    for (old_folder, new_folder) in [
        (r"C:\Windows", "相册"),
        ("旅行", r"..\..\outside"),
        ("旅行", ".frameshelf"),
        ("旅行", "旅行"),
    ] {
        write_journal(
            &library_model,
            old_folder,
            new_folder,
            FolderRenamePhase::Renamed,
        );
        assert!(!recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
        assert!(!pending_rename_path(&library_model).exists());
    }

    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records[0].stored_path, join_path(&["旅行", "a.jpg"]));
}
