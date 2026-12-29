use super::*;

#[test]
fn rename_batch_names_the_files_in_order_and_updates_the_records() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let first = create_file(&workspace, "Library/照片/a.jpg", "a");
    let second = create_file(&workspace, "Library/照片/b.jpg", "b");
    let third = create_file(&workspace, "Library/照片/c.jpg", "c");

    let records = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
            library_record(&join_path(&["照片", "c.jpg"]), "c.jpg"),
        ])
        .unwrap();

    let (result, values) = run_with_progress(|progress| {
        rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "  假期  ",
            Some(progress),
            &cancel,
        )
        .unwrap()
    });

    assert_eq!(result.renamed_count, 3);
    assert_eq!(result.skipped_count, 0);
    assert_eq!(result.failed_count, 0);
    assert!(result.errors.is_empty());

    let folder = Path::new(library_model.root_path()).join("照片");
    assert!(!first.exists());
    assert!(!second.exists());
    assert!(!third.exists());
    assert_eq!(
        fs::read_to_string(folder.join("假期 (1).jpg")).unwrap(),
        "a"
    );
    assert_eq!(
        fs::read_to_string(folder.join("假期 (2).jpg")).unwrap(),
        "b"
    );
    assert_eq!(
        fs::read_to_string(folder.join("假期 (3).jpg")).unwrap(),
        "c"
    );

    let stored: HashMap<i64, MediaRecord> = store
        .query_media(&MediaQuery::default())
        .unwrap()
        .into_iter()
        .map(|record| (record.id, record))
        .collect();

    assert_eq!(stored[&records[0].id].file_name, "假期 (1).jpg");
    assert_eq!(stored[&records[1].id].file_name, "假期 (2).jpg");
    assert_eq!(stored[&records[2].id].file_name, "假期 (3).jpg");
    assert!(stored.values().all(|record| record.folder == "照片"));
    assert_eq!(
        values,
        vec![
            MediaOperationProgress::new(3, 0),
            MediaOperationProgress::new(3, 1),
            MediaOperationProgress::new(3, 2),
            MediaOperationProgress::new(3, 3),
        ]
    );
}

#[test]
fn rename_batch_skips_referenced_files() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "a");
    create_file(&workspace, "Library/照片/b.jpg", "b");
    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

    let records = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            referenced_record(&referenced_path),
            library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let result = rename_media_batch(
        &library_model,
        store.as_ref(),
        &records,
        "假期",
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.renamed_count, 2);
    assert_eq!(result.skipped_count, 1);
    assert_eq!(result.failed_count, 0);
    assert!(referenced_path.is_file());

    let folder = Path::new(library_model.root_path()).join("照片");
    assert!(folder.join("假期 (1).jpg").is_file());
    assert!(folder.join("假期 (2).jpg").is_file());

    let referenced = store
        .query_media(&MediaQuery::default())
        .unwrap()
        .into_iter()
        .find(|record| record.id == records[1].id)
        .unwrap();
    assert_eq!(
        referenced.stored_path,
        referenced_path.to_string_lossy().into_owned()
    );
}

#[test]
fn rename_batch_reports_missing_files_without_renumbering_the_rest() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "a");
    create_file(&workspace, "Library/照片/b.jpg", "b");

    let records = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["照片", "gone.jpg"]), "gone.jpg"),
            library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let result = rename_media_batch(
        &library_model,
        store.as_ref(),
        &records,
        "假期",
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.renamed_count, 2);
    assert_eq!(result.failed_count, 1);
    assert_eq!(result.errors.len(), 1);
    assert!(result.errors[0].contains("gone.jpg"));

    // 缺失的文件不占用编号：其余文件的编号保持连续。
    let folder = Path::new(library_model.root_path()).join("照片");
    assert!(folder.join("假期 (1).jpg").is_file());
    assert!(folder.join("假期 (2).jpg").is_file());
}

#[test]
fn rename_batch_skips_names_that_are_already_in_use() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a.jpg", "a");
    create_file(&workspace, "Library/照片/b.jpg", "b");
    let existing = create_file(&workspace, "Library/照片/假期 (1).jpg", "existing");

    let records = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let result = rename_media_batch(
        &library_model,
        store.as_ref(),
        &records,
        "假期",
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.renamed_count, 2);

    let folder = Path::new(library_model.root_path()).join("照片");
    assert_eq!(fs::read_to_string(&existing).unwrap(), "existing");
    assert_eq!(
        fs::read_to_string(folder.join("假期 (2).jpg")).unwrap(),
        "a"
    );
    assert_eq!(
        fs::read_to_string(folder.join("假期 (3).jpg")).unwrap(),
        "b"
    );
}

#[test]
fn rename_batch_skips_the_names_of_files_that_are_still_waiting() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/照片/a (1).jpg", "one");
    create_file(&workspace, "Library/照片/a (2).jpg", "two");

    let records = store
        .add_media(&[
            library_record(&join_path(&["照片", "a (1).jpg"]), "a (1).jpg"),
            library_record(&join_path(&["照片", "a (2).jpg"]), "a (2).jpg"),
        ])
        .unwrap();

    // 按显示顺序，两个文件正好想要对方的名字。仍被尚未重命名的文件占用的名字
    // 会被跳过，因此两个文件都不会被覆盖，也不会出现两条记录短暂共用同一个路径。
    let result = rename_media_batch(
        &library_model,
        store.as_ref(),
        &[records[1].clone(), records[0].clone()],
        "a (1)",
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.renamed_count, 2);
    assert_eq!(result.failed_count, 0);
    assert!(result.errors.is_empty());

    let folder = Path::new(library_model.root_path()).join("照片");
    assert_eq!(fs::read_to_string(folder.join("a (3).jpg")).unwrap(), "two");
    assert_eq!(fs::read_to_string(folder.join("a (4).jpg")).unwrap(), "one");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);

    let renamed: HashMap<i64, MediaRecord> = store
        .query_media(&MediaQuery::default())
        .unwrap()
        .into_iter()
        .map(|record| (record.id, record))
        .collect();
    assert_eq!(renamed[&records[1].id].file_name, "a (3).jpg");
    assert_eq!(renamed[&records[0].id].file_name, "a (4).jpg");
}

#[test]
fn rename_batch_rejects_invalid_names_before_touching_the_files() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let first = create_file(&workspace, "Library/照片/a.jpg", "a");
    let second = create_file(&workspace, "Library/照片/b.jpg", "b");

    let records = store
        .add_media(&[
            library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    for name in ["", "   ", "a\\b", "a/b", "a:b", "..", "末尾.", "CON"] {
        assert_invalid(rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            name,
            None,
            &cancel,
        ));
        assert!(first.is_file());
        assert!(second.is_file());

        let mut stored: Vec<String> = store
            .query_media(&MediaQuery::default())
            .unwrap()
            .into_iter()
            .map(|record| record.file_name)
            .collect();
        stored.sort();
        assert_eq!(stored, vec!["a.jpg".to_string(), "b.jpg".to_string()]);
    }
}

#[test]
fn rename_batch_numbers_across_folders_and_validates_generated_names() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/A/a.jpg", "a");
    create_file(&workspace, "Library/B/b.jpg", "b");
    let records = store
        .add_media(&[
            library_record(&join_path(&["A", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["B", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let result = rename_media_batch(
        &library_model,
        store.as_ref(),
        &records,
        "假期",
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.renamed_count, 2);
    let root = Path::new(library_model.root_path());
    assert_eq!(
        fs::read_to_string(root.join("A").join("假期 (1).jpg")).unwrap(),
        "a"
    );
    assert_eq!(
        fs::read_to_string(root.join("B").join("假期 (2).jpg")).unwrap(),
        "b"
    );

    let too_long = "a".repeat(251);
    let source_a = root.join("A").join("假期 (1).jpg");
    let source_b = root.join("B").join("假期 (2).jpg");
    let updated = store.query_media(&MediaQuery::default()).unwrap();
    let result = rename_media_batch(
        &library_model,
        store.as_ref(),
        &updated,
        &too_long,
        None,
        &cancel,
    );
    assert_invalid(result);
    assert!(source_a.is_file());
    assert!(source_b.is_file());
    assert!(fs::read_dir(root.join("A")).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("aaaa")
    }));
}

#[test]
fn rename_batch_with_only_referenced_files_returns_skipped_counts() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
    let records = store
        .add_media(&[referenced_record(&referenced_path)])
        .unwrap();

    let (result, values) = run_with_progress(|progress| {
        rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "假期",
            Some(progress),
            &cancel,
        )
        .unwrap()
    });

    assert_eq!(result.renamed_count, 0);
    assert_eq!(result.skipped_count, 1);
    assert_eq!(result.failed_count, 0);
    assert!(result.errors.is_empty());
    assert_eq!(
        values,
        vec![
            MediaOperationProgress::new(1, 0),
            MediaOperationProgress::new(1, 1),
        ]
    );
}

#[test]
fn rename_batch_checks_cancellation_before_progress() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();
    cancel.cancel();

    let records = store
        .add_media(&[library_record("a.jpg", "a.jpg")])
        .unwrap();
    let (result, values) = run_with_progress(|progress| {
        rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "b",
            Some(progress),
            &cancel,
        )
    });

    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(values.is_empty());
}
