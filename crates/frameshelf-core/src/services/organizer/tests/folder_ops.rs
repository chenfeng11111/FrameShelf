use super::*;

#[test]
fn get_folders_lists_nested_and_empty_folders_but_not_the_data_directory() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let root = Path::new(library_model.root_path());

    fs::create_dir_all(root.join("旅行").join("2024")).unwrap();
    fs::create_dir_all(root.join("空文件夹")).unwrap();
    fs::create_dir_all(
        library_model
            .data_directory()
            .join(Library::THUMBNAIL_DIRECTORY_NAME),
    )
    .unwrap();

    let folders = get_folders(&library_model).unwrap();
    let mut expected = vec![
        join_path(&["旅行", "2024"]),
        "旅行".to_string(),
        "空文件夹".to_string(),
    ];
    expected.sort_by_key(|folder| folder.to_lowercase());

    assert_eq!(folders, expected);
}

#[test]
fn get_folders_skips_data_directories_at_any_depth_and_handles_missing_root() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let root = Path::new(library_model.root_path());

    fs::create_dir_all(root.join("旅行").join(".frameshelf").join("nested")).unwrap();
    fs::create_dir_all(root.join("旅行").join(".FRAMESHELF")).unwrap();
    fs::create_dir_all(root.join("b")).unwrap();
    fs::create_dir_all(root.join("A")).unwrap();

    assert_eq!(get_folders(&library_model).unwrap(), vec!["A", "b", "旅行"]);

    let missing = Library::new(
        workspace.path().join("不存在的库").to_string_lossy(),
        "缺失",
    );
    assert!(get_folders(&missing).unwrap().is_empty());
}

#[test]
fn create_folder_at_root_and_below_another_folder() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let cancel = CancelToken::new();

    let root = create_folder(&library_model, None, "  旅行  ", &cancel).unwrap();
    let nested = create_folder(&library_model, Some(&root), "2024", &cancel).unwrap();

    assert_eq!(root, "旅行");
    assert_eq!(nested, join_path(&["旅行", "2024"]));
    assert!(
        Path::new(library_model.root_path())
            .join("旅行")
            .join("2024")
            .is_dir()
    );
    assert!(get_folders(&library_model).unwrap().contains(&nested));
}

#[test]
fn create_folder_rejects_duplicates() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let cancel = CancelToken::new();

    create_folder(&library_model, None, "旅行", &cancel).unwrap();

    let result = create_folder(&library_model, None, "旅行", &cancel);
    assert_invalid_message(result, "文件夹“旅行”已存在。");
}

#[test]
fn create_folder_rejects_invalid_names() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let cancel = CancelToken::new();

    for name in ["", "   ", "a\\b", "a/b", "a:b", "..", ".", "末尾."] {
        assert_invalid(create_folder(&library_model, None, name, &cancel));
        assert!(get_folders(&library_model).unwrap().is_empty());
    }
}

#[test]
fn create_folder_rejects_parents_outside_the_library() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let cancel = CancelToken::new();

    assert_invalid(create_folder(&library_model, Some(".."), "外部", &cancel));
    assert_invalid(create_folder(
        &library_model,
        Some(Library::DATA_DIRECTORY_NAME),
        "内部",
        &cancel,
    ));
    assert_invalid(create_folder(
        &library_model,
        Some(".FRAMESHELF"),
        "内部",
        &cancel,
    ));
}

#[test]
fn create_folder_rejects_existing_file_and_wraps_io_failure() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let cancel = CancelToken::new();

    create_file(&workspace, "Library/同名", "file");
    assert_invalid_message(
        create_folder(&library_model, None, "同名", &cancel),
        "文件夹“同名”已存在。",
    );

    create_file(&workspace, "Library/文件", "file");
    assert_other_contains(
        create_folder(&library_model, Some("文件"), "子文件夹", &cancel),
        "无法创建文件夹“子文件夹”",
    );
}

#[test]
fn create_folder_checks_cancellation_first_and_accepts_boundary_length() {
    let workspace = tempfile::tempdir().unwrap();
    let library_model = create_test_library(&workspace);
    let cancel = CancelToken::new();

    let boundary = "a".repeat(MAX_FOLDER_NAME_LENGTH);
    assert_eq!(
        create_folder(&library_model, None, &boundary, &cancel).unwrap(),
        boundary
    );

    let too_long = "a".repeat(MAX_FOLDER_NAME_LENGTH + 1);
    assert_invalid(create_folder(&library_model, None, &too_long, &cancel));

    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert!(matches!(
        create_folder(&library_model, None, "", &cancelled),
        Err(Error::Cancelled)
    ));
}

#[test]
fn name_validation_matches_legacy_boundaries() {
    assert!(validate_folder_name(&"a".repeat(100)).is_ok());
    assert_eq!(
        validate_folder_name(&"a".repeat(101))
            .unwrap_err()
            .to_string(),
        "invalid input: 文件夹名称不能超过 100 个字符。"
    );
    assert!(validate_folder_name(&"😀".repeat(50)).is_ok());
    assert_invalid(validate_folder_name(&"😀".repeat(51)));
    assert_eq!(
        validate_folder_name("a.").unwrap_err().to_string(),
        "invalid input: 文件夹名称不能以句点结尾。"
    );

    assert!(validate_file_name(&"a".repeat(251), ".jpg").is_ok());
    assert_invalid(validate_file_name(&"a".repeat(252), ".jpg"));
    assert!(validate_file_name(&"😀".repeat(125), ".jpg").is_ok());
    assert_invalid(validate_file_name(&"😀".repeat(126), ".jpg"));
    assert_invalid(validate_file_name("a ", ".jpg"));
    assert_invalid(validate_file_name("a\u{1}", ".jpg"));
    assert!(matches!(
        validate_file_name("CON", ".txt"),
        Err(Error::Invalid(message)) if message == "“CON”是 Windows 保留名称，不能用作文件名。"
    ));
    assert_invalid(validate_file_name("nul.txt", ".jpg"));
    assert_invalid(validate_file_name("clock$", ".jpg"));
    assert_invalid(validate_file_name("com1", ".jpg"));
    assert_invalid(validate_file_name("lpt9", ".jpg"));
    assert_invalid(validate_file_name(".", ".jpg"));
    assert_invalid(validate_file_name("..", ".jpg"));
}
