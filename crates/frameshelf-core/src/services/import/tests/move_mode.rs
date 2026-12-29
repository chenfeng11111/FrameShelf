use super::*;

#[test]
fn move_mode_moves_files_and_removes_the_empty_source_folder() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let timestamp = utc_time(2024, 4, 5, 6, 7, 8);
    let next_day = timestamp + Duration::from_secs(86_400);
    let source_folder = workspace_path(&workspace, "来源");
    let first_source = create_file(&workspace, r"来源\旅行\a.jpg", b"image-a", Some(timestamp));
    let second_source = create_file(
        &workspace,
        r"来源\旅行\sub\b.mp4",
        &[1, 2, 3, 4, 5],
        Some(next_day),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Move,
            target_folder: Some("导入".to_string()),
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 2);
    assert_eq!(result.skipped_count, 0);
    assert_eq!(result.failed_count, 0);
    assert!(result.errors.is_empty());
    assert!(!first_source.exists());
    assert!(!second_source.exists());
    assert!(!source_folder.exists());

    let records = query_all(store.as_ref());
    let first = records
        .iter()
        .find(|record| record.file_name == "a.jpg")
        .unwrap();
    let second = records
        .iter()
        .find(|record| record.file_name == "b.mp4")
        .unwrap();

    assert_eq!(
        first.stored_path,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("a.jpg")
            .to_string_lossy()
    );
    assert_eq!(
        second.stored_path,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("sub")
            .join("b.mp4")
            .to_string_lossy()
    );
    assert_eq!(
        read_string(&first.resolve_path(library.root_path()).unwrap()),
        "image-a"
    );
    assert_eq!(
        fs::read(second.resolve_path(library.root_path()).unwrap()).unwrap(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(
        modified_second(&first.resolve_path(library.root_path()).unwrap()),
        epoch_second_floor(timestamp)
    );
}

#[test]
fn move_mode_never_scans_or_cleans_through_linked_directories() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source_folder = workspace_path(&workspace, "来源");
    create_file(&workspace, r"来源\a.jpg", b"image", None);

    // 链接指向来源目录之外：其中的媒体不能被导入，其中的空目录也不能被清理。
    let outside = workspace_path(&workspace, "外部");
    create_file(&workspace, r"外部\secret.jpg", b"secret", None);
    fs::create_dir_all(outside.join("empty-sub")).unwrap();
    let link = source_folder.join("link");
    if std::os::windows::fs::symlink_dir(&outside, &link).is_err() {
        // 创建符号链接需要特权；没有特权时跳过本测试。
        return;
    }

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Move,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    assert!(outside.join("secret.jpg").is_file());
    assert!(outside.join("empty-sub").is_dir());
    assert!(link.exists());
}

#[test]
fn move_mode_keeps_source_folders_that_still_hold_other_files() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source_folder = workspace_path(&workspace, "来源");
    let source = create_file(&workspace, r"来源\a.jpg", b"image", None);
    let other = create_file(&workspace, r"来源\notes.txt", b"notes", None);

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source_folder)],
            mode: ImportMode::Move,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    assert!(!source.exists());
    assert!(other.is_file());
    assert!(source_folder.is_dir());
    assert_eq!(media_files(&library).len(), 1);
}

#[test]
fn move_mode_keeps_the_original_when_an_identical_file_exists() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
    let source = create_file(&workspace, r"来源\a.jpg", b"same-content", Some(timestamp));
    create_file(
        &workspace,
        r"Library\a.jpg",
        b"same-content",
        Some(timestamp),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Move,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    assert_eq!(result.failed_count, 0);
    assert!(source.is_file());
    assert_eq!(media_files(&library).len(), 1);

    assert_eq!(result.errors.len(), 1);
    assert!(result.errors[0].contains("原文件保留在原位置"));

    let record = single_record(store.as_ref());
    assert_eq!(record.stored_path, "a.jpg");
}

#[test]
fn move_mode_renames_when_the_target_name_is_taken() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source = create_file(
        &workspace,
        r"来源\a.jpg",
        b"new-content",
        Some(utc_time(2024, 1, 1, 0, 0, 0)),
    );
    create_file(
        &workspace,
        r"Library\a.jpg",
        b"old-content",
        Some(utc_time(2020, 1, 1, 0, 0, 0)),
    );

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Move,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 1);
    assert!(!source.exists());

    let record = single_record(store.as_ref());
    assert_eq!(record.stored_path, "a (1).jpg");
    assert_eq!(
        read_string(&Path::new(library.root_path()).join("a (1).jpg")),
        "new-content"
    );
    assert_eq!(
        read_string(&Path::new(library.root_path()).join("a.jpg")),
        "old-content"
    );
}

#[test]
fn move_mode_reports_a_file_that_cannot_be_moved() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);

    let source = create_file(&workspace, r"来源\a.jpg", b"locked", None);
    // 可移植地模拟“目标位置无法写入”：在目标路径上放一个目录，
    // 使移动失败而源文件保持完好（旧版测试通过独占共享锁实现同一目的）。
    fs::create_dir(Path::new(library.root_path()).join("a.jpg")).unwrap();

    let result = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Move,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 0);
    assert_eq!(result.failed_count, 1);
    assert_eq!(result.errors.len(), 1);
    assert!(source.is_file());
    assert!(media_files(&library).is_empty());
}
