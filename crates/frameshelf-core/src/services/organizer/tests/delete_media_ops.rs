use super::*;

#[test]
fn delete_media_files_removes_library_files_and_treats_missing_ones_as_removed() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let present = create_file(&workspace, "Library/旅行/a.jpg", "a");
    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

    let records = store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "gone.jpg"]), "gone.jpg"),
            referenced_record(&referenced_path),
            referenced_record(&workspace.path().join("外部").join("gone.jpg")),
        ])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::new();
    let result = delete_media_files(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        &records,
        None,
        &cancel,
    )
    .unwrap();

    // 每条记录都可以移除：存在的文件被删除，缺失的文件本就不在，而外部引用的
    // 文件永远不会被触碰。
    let mut expected_ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    expected_ids.sort_unstable();
    let mut actual_ids = result.removable_ids.clone();
    actual_ids.sort_unstable();
    assert_eq!(actual_ids, expected_ids);
    assert!(result.failures.is_empty());
    assert_eq!(recycle_bin.files(), vec![present.clone()]);
    assert!(!present.exists());
    assert!(referenced_path.is_file());

    // 按任务要求，函数已经删除可移除 id 的记录；再次删除是幂等的。
    assert!(
        store
            .query_media(&MediaQuery::default())
            .unwrap()
            .is_empty()
    );
    store.remove_media(&result.removable_ids).unwrap();
    assert!(
        store
            .query_media(&MediaQuery::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn delete_media_files_keeps_the_record_when_the_file_cannot_be_deleted() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    let records = store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::failing("文件正被占用。");
    let result = delete_media_files(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        &records,
        None,
        &cancel,
    )
    .unwrap();

    assert!(result.removable_ids.is_empty());
    assert_eq!(result.failures, vec!["a.jpg：文件正被占用。"]);
    assert!(
        Path::new(library_model.root_path())
            .join("旅行")
            .join("a.jpg")
            .is_file()
    );
    assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 1);
}

#[test]
fn delete_media_files_treats_a_file_that_disappeared_before_deletion_as_removed() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    let records = store
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::missing();
    let result = delete_media_files(
        &library_model,
        store.as_ref(),
        &recycle_bin,
        &records,
        None,
        &cancel,
    )
    .unwrap();

    assert_eq!(result.removable_ids, vec![records[0].id]);
    assert!(result.failures.is_empty());
    assert!(
        store
            .query_media(&MediaQuery::default())
            .unwrap()
            .is_empty()
    );

    let workspace_io = tempfile::tempdir().unwrap();
    let library_io = create_test_library(&workspace_io);
    let store_io = open_test_store(&library_io);
    create_file(&workspace_io, "Library/旅行/a.jpg", "a");
    let records_io = store_io
        .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
        .unwrap();
    let result_io = delete_media_files(
        &library_io,
        store_io.as_ref(),
        &RecordingRecycleBin::missing_io(),
        &records_io,
        None,
        &cancel,
    )
    .unwrap();
    assert_eq!(result_io.removable_ids, vec![records_io[0].id]);
    assert!(result_io.failures.is_empty());
}

#[test]
fn delete_media_files_reports_progress_for_every_record() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/旅行/gone.jpg", "gone");
    let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

    let records = store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "missing.jpg"]), "missing.jpg"),
            referenced_record(&referenced_path),
        ])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::new();
    let (result, values) = run_with_progress(|progress| {
        delete_media_files(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            &records,
            Some(progress),
            &cancel,
        )
        .unwrap()
    });

    assert_eq!(result.removable_ids.len(), 3);
    // 第一个文件之前报告一次，之后每条记录报告一次，包括缺失的资源库文件
    // 和从未被触碰的外部引用文件。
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
fn delete_media_files_progress_includes_failed_records_and_respects_cancel() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/旅行/a.jpg", "a");
    create_file(&workspace, "Library/旅行/b.jpg", "b");
    let records = store
        .add_media(&[
            library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["旅行", "b.jpg"]), "b.jpg"),
        ])
        .unwrap();

    let recycle_bin = RecordingRecycleBin::failing("文件正被占用。");
    let (result, values) = run_with_progress(|progress| {
        delete_media_files(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            &records,
            Some(progress),
            &cancel,
        )
        .unwrap()
    });

    assert!(result.removable_ids.is_empty());
    assert_eq!(result.failures.len(), 2);
    assert_eq!(
        values,
        vec![
            MediaOperationProgress::new(2, 0),
            MediaOperationProgress::new(2, 1),
            MediaOperationProgress::new(2, 2),
        ]
    );
    assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 2);

    let cancelled = CancelToken::new();
    cancelled.cancel();
    let (result, values) = run_with_progress(|progress| {
        delete_media_files(
            &library_model,
            store.as_ref(),
            &RecordingRecycleBin::new(),
            &records,
            Some(progress),
            &cancelled,
        )
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(values.is_empty());
}
