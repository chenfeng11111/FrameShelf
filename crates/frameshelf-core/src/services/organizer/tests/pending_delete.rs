use super::*;

#[test]
fn pending_delete_recovery_removes_only_records_whose_files_are_gone() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let store = open_test_store(&library_model);

    create_file(&workspace, "Library/gone/a.jpg", "a");
    create_file(&workspace, "Library/still/keep.jpg", "keep");
    let inserted = store
        .add_media(&[
            library_record(&join_path(&["gone", "a.jpg"]), "a.jpg"),
            library_record(&join_path(&["still", "keep.jpg"]), "keep.jpg"),
        ])
        .unwrap();

    // gone 目录已进回收站（磁盘消失），still 仍在磁盘上。
    fs::remove_dir_all(Path::new(library_model.root_path()).join("gone")).unwrap();
    let journal_path = library_model
        .data_directory()
        .join("pending-delete-test.jsonl");
    let entries = [
        PendingDeleteEntry::Folder {
            folder: "gone".to_string(),
        },
        PendingDeleteEntry::Media {
            id: inserted[1].id,
            stored_path: join_path(&["still", "keep.jpg"]),
        },
    ];
    let text = entries
        .iter()
        .map(|entry| serde_json::to_string(entry).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&journal_path, format!("{text}\n")).unwrap();

    let errors = recover_pending_deletes(&library_model, store.as_ref());
    assert!(errors.is_empty(), "{errors:?}");
    let remaining = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].stored_path, join_path(&["still", "keep.jpg"]));
    assert!(!journal_path.exists());
}
