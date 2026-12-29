use super::*;

#[test]
fn recovery_journal_rolls_back_unregistered_imports_and_keeps_committed_ones() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    // 已成功导入并登记的库存文件：恢复时绝不能被删除。
    let committed_source = create_file(&workspace, r"来源\committed.jpg", b"committed", None);
    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&committed_source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(result.imported_count, 1);
    let committed = single_record(store.as_ref());
    let committed_target = committed.resolve_path(library.root_path()).unwrap();
    assert!(committed_target.is_file());

    // 未登记且留在库内的副本。
    let copy_source = create_file(&workspace, r"来源\copy.jpg", b"copy-source", None);
    let copy_target = Path::new(library.root_path())
        .join("rollback")
        .join("copy.jpg");
    fs::create_dir_all(copy_target.parent().unwrap()).unwrap();
    fs::write(&copy_target, b"unregistered-copy").unwrap();

    // 已被移走、但尚未写入记录的源文件。
    let moved_source = workspace_path(&workspace, r"来源\moved.jpg");
    let moved_target = Path::new(library.root_path())
        .join("rollback")
        .join("moved.jpg");
    fs::write(&moved_target, b"moved-bytes").unwrap();

    let journal_path = library.data_directory().join("import-test-recovery.jsonl");
    let entry_for = |mode: ImportMode, source: &str, stored: &str, target: &Path| {
        let metadata = fs::metadata(target).unwrap();
        let modified = metadata
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap();
        ImportJournalEntry {
            mode,
            source: source.to_string(),
            stored_path: stored.to_string(),
            size: metadata.len(),
            modified_secs: modified.as_secs(),
            modified_nanos: modified.subsec_nanos(),
        }
    };
    let entries = [
        entry_for(
            ImportMode::Copy,
            &path_text(&committed_source),
            &committed.stored_path,
            &committed_target,
        ),
        entry_for(
            ImportMode::Copy,
            &path_text(&copy_source),
            &Path::new("rollback").join("copy.jpg").to_string_lossy(),
            &copy_target,
        ),
        entry_for(
            ImportMode::Move,
            &path_text(&moved_source),
            &Path::new("rollback").join("moved.jpg").to_string_lossy(),
            &moved_target,
        ),
    ];
    let text = entries
        .iter()
        .map(|entry| serde_json::to_string(entry).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&journal_path, format!("{text}\n")).unwrap();

    let errors = recover_pending_imports(&library, store.as_ref());
    assert!(errors.is_empty(), "{errors:?}");
    assert!(committed_target.is_file(), "已登记文件必须保留");
    assert!(!copy_target.exists(), "未登记的复制副本必须删除");
    assert!(!moved_target.exists(), "未登记的移动目标必须移走");
    assert_eq!(fs::read(&moved_source).unwrap(), b"moved-bytes");
    assert_eq!(query_all(store.as_ref()).len(), 1);
    assert!(!journal_path.exists(), "恢复成功后应删除日志");
}

#[test]
fn recovery_journal_never_deletes_external_file_with_mismatched_metadata() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);
    let source = create_file(&workspace, r"来源\race.jpg", b"ours", None);

    let target = Path::new(library.root_path())
        .join("rollback")
        .join("race.jpg");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, b"external-content").unwrap();

    let journal_path = library.data_directory().join("import-test-race.jsonl");
    let entry = ImportJournalEntry {
        mode: ImportMode::Copy,
        source: path_text(&source),
        stored_path: Path::new("rollback")
            .join("race.jpg")
            .to_string_lossy()
            .into_owned(),
        size: 999,
        modified_secs: 1,
        modified_nanos: 0,
    };
    fs::write(
        &journal_path,
        format!("{}\n", serde_json::to_string(&entry).unwrap()),
    )
    .unwrap();

    let errors = recover_pending_imports(&library, store.as_ref());
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(fs::read(&target).unwrap(), b"external-content");
    assert!(!journal_path.exists());
}
