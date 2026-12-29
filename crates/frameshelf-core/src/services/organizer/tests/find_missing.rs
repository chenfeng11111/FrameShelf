use super::*;

#[test]
fn find_missing_media_reports_progress_like_browse_view() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    // 两条记录对应的文件不在磁盘上：检查时应当报告进度并返回它们。
    let inserted = store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
        ])
        .unwrap();

    let (missing, reports) = run_with_progress(|progress| {
        find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel).unwrap()
    });

    // 第一块之前报告一次，之后报告一次；总数是待检查的文件数。
    assert_eq!(
        reports,
        vec![
            MediaOperationProgress::new(2, 0),
            MediaOperationProgress::new(2, 2),
        ]
    );
    let mut missing_ids: Vec<i64> = missing.iter().map(|record| record.id).collect();
    missing_ids.sort_unstable();
    let mut expected_ids: Vec<i64> = inserted.iter().map(|record| record.id).collect();
    expected_ids.sort_unstable();
    assert_eq!(missing_ids, expected_ids);
}

#[test]
fn find_missing_media_uses_chunks_of_48_and_reports_only_missing_records() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let mut records = Vec::new();
    let mut expected_missing_names = Vec::new();

    for index in 0..50 {
        let file_name = format!("f{index:02}.jpg");
        let stored_path = file_name.clone();

        if index % 2 == 0 {
            create_file(&workspace, &format!("Library/{file_name}"), "present");
        } else {
            expected_missing_names.push(file_name.clone());
        }

        records.push(library_record(&stored_path, &file_name));
    }

    create_file(&workspace, "外部/present.jpg", "present");
    records.push(referenced_record(
        &workspace.path().join("外部").join("present.jpg"),
    ));
    records.push(referenced_record(
        &workspace.path().join("外部").join("gone.jpg"),
    ));
    expected_missing_names.push("gone.jpg".to_string());

    store.add_media(&records).unwrap();

    let (missing, reports) = run_with_progress(|progress| {
        find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel).unwrap()
    });

    let mut missing_names: Vec<String> = missing
        .iter()
        .map(|record| record.file_name.clone())
        .collect();
    missing_names.sort();
    expected_missing_names.sort();
    assert_eq!(missing_names, expected_missing_names);

    // 共 52 条记录：初始报告一次，第一块 48 条后报告一次，第二块 4 条后报告一次。
    assert_eq!(
        reports,
        vec![
            MediaOperationProgress::new(52, 0),
            MediaOperationProgress::new(52, 48),
            MediaOperationProgress::new(52, 52),
        ]
    );
}

#[test]
fn find_missing_media_returns_no_progress_for_empty_library_and_respects_cancel() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let (missing, reports) = run_with_progress(|progress| {
        find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel).unwrap()
    });
    assert!(missing.is_empty());
    assert!(reports.is_empty());

    store
        .add_media(&[
            library_record("a.jpg", "a.jpg"),
            library_record("b.jpg", "b.jpg"),
        ])
        .unwrap();
    cancel.cancel();

    let (result, reports) = run_with_progress(|progress| {
        find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel)
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(reports, vec![MediaOperationProgress::new(2, 0)]);
}

#[test]
fn find_missing_media_stops_between_chunks_when_progress_cancels() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);
    let cancel = CancelToken::new();

    let records: Vec<MediaRecord> = (0..50)
        .map(|index| library_record(&format!("f{index:02}.jpg"), &format!("f{index:02}.jpg")))
        .collect();
    store.add_media(&records).unwrap();

    let values = RefCell::new(Vec::new());
    let reporter_token = cancel.clone();
    let sink = |progress: MediaOperationProgress| {
        values.borrow_mut().push(progress.clone());

        if progress.completed == 0 {
            reporter_token.cancel();
        }
    };

    let result = find_missing_media(&library_model, store.as_ref(), Some(&sink), &cancel);

    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(
        values.into_inner(),
        vec![MediaOperationProgress::new(50, 0)]
    );
}
