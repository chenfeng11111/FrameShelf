use super::*;

#[test]
fn save_then_load_round_trips_values() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("config").join("settings.json");
    let first = service_at(&path);
    let mut settings = first.load();
    let library = library_in(&workspace, "库一", "库一");

    settings.window_width = 1500.0;
    settings.window_height = 900.0;
    settings.window_maximized = true;
    settings.left_column_ratio = 0.25;
    settings.right_column_ratio = 0.3;
    settings.duplicate_preview_ratio = 0.4;
    settings.duplicate_tolerance_ms = 500;
    settings.duplicate_picture_tolerance_percent = 95;
    settings.left_top_ratio = 0.7;
    settings.right_top_ratio = 0.4;
    settings.items_per_row = 8;
    settings.playback_rate = 1.5;
    settings.playback_volume = 65;
    settings.playback_muted = true;
    settings.thumbnail_cache_limit_bytes = 512 * 1024 * 1024;
    add_recent_library(&mut settings, &library, NOW_ISO);

    first.save(&settings).unwrap();

    let second = service_at(&path).load();

    assert_eq!(second.window_width, 1500.0);
    assert_eq!(second.window_height, 900.0);
    assert!(second.window_maximized);
    assert_eq!(second.left_column_ratio, 0.25);
    assert_eq!(second.right_column_ratio, 0.3);
    assert_eq!(second.duplicate_preview_ratio, 0.4);
    assert_eq!(second.duplicate_tolerance_ms, 500);
    assert_eq!(second.duplicate_picture_tolerance_percent, 95);
    assert_eq!(second.left_top_ratio, 0.7);
    assert_eq!(second.right_top_ratio, 0.4);
    assert_eq!(second.items_per_row, 8);
    assert_eq!(second.playback_rate, 1.5);
    assert_eq!(second.playback_volume, 65);
    assert!(second.playback_muted);
    assert_eq!(second.thumbnail_cache_limit_bytes, 512 * 1024 * 1024);

    assert_eq!(second.recent_libraries.len(), 1);
    let recent = &second.recent_libraries[0];
    assert_eq!(recent.name, "库一");
    assert_eq!(recent.path, library.root_path());
    assert_eq!(recent.last_opened, NOW_ISO);
}

#[test]
fn corrupt_file_is_moved_aside_and_defaults_are_used() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(&path, "{ definitely not json");

    let loaded = service_at(&path).load();

    assert_eq!(loaded.window_width, 1320.0);
    assert!(loaded.recent_libraries.is_empty());
    assert!(!path.exists());
    let backups = bad_files_for(&path);
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(
        std::fs::read_to_string(&backups[0]).unwrap(),
        "{ definitely not json"
    );
}

#[test]
fn load_with_notice_reports_discarded_corrupt_settings() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(&path, "{ definitely not json");

    let (loaded, notice) = service_at(&path).load_with_notice();

    assert_eq!(loaded, AppSettings::default());
    let notice = notice.expect("应返回读取失败提示");
    assert!(notice.contains("使用新版默认设置"), "notice={notice}");
    assert!(!path.exists());
    assert_eq!(bad_files_for(&path).len(), 1);

    let clean_path = workspace.path().join("clean.json");
    let (_, notice) = service_at(&clean_path).load_with_notice();
    assert!(notice.is_none());
}

#[test]
fn corrupt_file_rename_keeps_existing_bad_file() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let bad_path = bad_path_for(&path);
    write_file(&bad_path, "older corrupted settings");
    write_file(&path, "{ still not json");

    let loaded = service_at(&path).load();

    assert_eq!(loaded, AppSettings::default());
    assert!(!path.exists());
    // 旧备份原样保留，新备份使用唯一名称。
    assert_eq!(
        std::fs::read_to_string(&bad_path).unwrap(),
        "older corrupted settings"
    );
    let backups = bad_files_for(&path);
    assert_eq!(backups.len(), 2, "{backups:?}");
    assert!(
        backups
            .iter()
            .any(|backup| std::fs::read_to_string(backup).unwrap() == "{ still not json")
    );
}

#[test]
fn unreadable_file_is_not_renamed_and_is_reported_separately() {
    use std::os::windows::fs::OpenOptionsExt;

    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(&path, r#"{ "windowWidth": 1500 }"#);

    // 独占打开模拟另一个进程占用文件（备份工具、杀软、同步盘）。
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .unwrap();

    let load = service_at(&path).load_checked();

    assert!(
        matches!(load, SettingsLoad::Unreadable { .. }),
        "unexpected load result: {load:?}"
    );
    assert!(path.exists(), "暂时无法读取的文件必须保持原样");
    assert!(bad_files_for(&path).is_empty());
    drop(_lock);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        r#"{ "windowWidth": 1500 }"#
    );
}

#[test]
fn load_checked_classifies_missing_and_corrupt_files() {
    let workspace = tempdir().unwrap();
    let missing = workspace.path().join("missing.json");
    assert_eq!(
        service_at(&missing).load_checked(),
        SettingsLoad::Loaded(AppSettings::default())
    );

    let corrupt = workspace.path().join("settings.json");
    write_file(&corrupt, "[]");
    assert!(matches!(
        service_at(&corrupt).load_checked(),
        SettingsLoad::Discarded { .. }
    ));
    assert_eq!(bad_files_for(&corrupt).len(), 1);
}

#[test]
fn non_object_and_wrong_type_json_are_treated_as_corrupt() {
    let cases = [
        "null",
        "[]",
        r#"{ "itemsPerRow": null }"#,
        r#"{ "windowWidth": "wide" }"#,
        r#"{ "recentLibraries": "not an array" }"#,
        "",
    ];

    for contents in cases {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, contents);

        let loaded = service_at(&path).load();

        assert_eq!(loaded, AppSettings::default(), "{contents}");
        assert!(!path.exists(), "{contents}");
        assert_eq!(bad_files_for(&path).len(), 1, "{contents}");
    }
}

#[test]
fn unknown_fields_are_ignored_and_missing_fields_use_defaults() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{
              "unknownFutureField": { "nested": [1, 2, 3] },
              "duplicatePreviewRatio": 0.4
            }"#,
    );
    let service = service_at(&path);

    let loaded = service.load();

    assert_eq!(loaded.duplicate_preview_ratio, 0.4);
    assert_eq!(loaded.window_width, AppSettings::default().window_width);
    assert_eq!(loaded.items_per_row, AppSettings::default().items_per_row);
    assert_eq!(loaded.rating_note, "");

    service.save(&loaded).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let object = saved.as_object().unwrap();
    assert!(!object.contains_key("unknownFutureField"));
    assert_eq!(object.len(), 22);
    assert_eq!(saved["duplicatePreviewRatio"].as_f64(), Some(0.4));
    assert_eq!(saved["duplicatePictureTolerancePercent"], json!(90));
    assert_eq!(saved["autoCheckUpdate"], json!(true));
    assert_eq!(saved["theme"], json!("dark"));

    assert_eq!(service.load(), loaded);
}

#[test]
fn theme_preference_round_trips_and_defaults_to_dark_for_legacy_files() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let service = service_at(&path);

    // 旧版设置没有 theme 字段：读取后默认暗色主题。
    write_file(&path, r#"{ "windowWidth": 1320 }"#);
    let legacy = service.load();
    assert_eq!(legacy.theme, AppTheme::Dark);

    let mut settings = legacy;
    settings.theme = AppTheme::Light;
    service.save(&settings).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["theme"], json!("light"));
    assert_eq!(service.load().theme, AppTheme::Light);

    settings.theme = AppTheme::Dark;
    service.save(&settings).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["theme"], json!("dark"));
    assert_eq!(service.load().theme, AppTheme::Dark);
}

#[test]
fn atomic_save_leaves_no_temp_files_and_overwrites_existing_file() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("config").join("settings.json");
    let service = service_at(&path);
    let mut settings = service.load();
    settings.window_width = 1500.0;

    service.save(&settings).unwrap();

    let directory = path.parent().unwrap();
    assert_eq!(
        directory_entries(directory),
        vec![OsString::from("settings.json")]
    );
    assert!(std::fs::read_dir(directory).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")
    }));

    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved["windowLeft"].is_null());
    assert!(saved["windowTop"].is_null());
    assert!(!saved.as_object().unwrap().contains_key("ffmpegPath"));
    assert!(!saved.as_object().unwrap().contains_key("leftColumnWidth"));
    assert!(!saved.as_object().unwrap().contains_key("rightColumnWidth"));

    settings.window_height = 950.0;
    service.save(&settings).unwrap();

    assert_eq!(
        directory_entries(directory),
        vec![OsString::from("settings.json")]
    );
    let reloaded = service.load();
    assert_eq!(reloaded.window_width, 1500.0);
    assert_eq!(reloaded.window_height, 950.0);
}

#[test]
fn save_failure_returns_error_and_cleans_up_temp_files() {
    let workspace = tempdir().unwrap();
    let target_as_directory = workspace.path().join("settings.json");
    std::fs::create_dir(&target_as_directory).unwrap();
    let service = service_at(&target_as_directory);

    let result = service.save(&AppSettings::default());

    assert!(matches!(result, Err(Error::Io(_))));
    assert_eq!(
        directory_entries(workspace.path()),
        vec![OsString::from("settings.json")]
    );

    let blocker = workspace.path().join("blocker");
    write_file(&blocker, "not a directory");
    let blocked_service = service_at(&blocker.join("settings.json"));

    let blocked_result = blocked_service.save(&AppSettings::default());

    assert!(blocked_result.is_err());
    assert_eq!(
        directory_entries(workspace.path()),
        vec![OsString::from("blocker"), OsString::from("settings.json")]
    );
}

#[test]
fn new_rejects_blank_paths_and_normalizes_relative_components() {
    assert!(matches!(
        AppSettingsService::new(""),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        AppSettingsService::new("   "),
        Err(Error::Invalid(_))
    ));

    let workspace = tempdir().unwrap();
    let unnormalized = workspace
        .path()
        .join("a")
        .join(".")
        .join("b")
        .join("..")
        .join("settings.json");
    let service = AppSettingsService::new(unnormalized).unwrap();

    assert_eq!(
        service.path(),
        workspace.path().join("a").join("settings.json")
    );
}

#[test]
fn default_path_uses_local_appdata_environment_variable() {
    let base = OsString::from(r"C:\Users\example\AppData\Local");
    let expected = PathBuf::from(&base)
        .join("FrameShelf")
        .join("settings.json");

    assert_eq!(default_path_from_local_appdata(Some(base)), Some(expected));
    assert_eq!(default_path_from_local_appdata(None), None);
    assert_eq!(default_path_from_local_appdata(Some(OsString::new())), None);

    if let Some(actual_base) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
        assert_eq!(
            AppSettingsService::default_path(),
            Some(
                PathBuf::from(actual_base)
                    .join("FrameShelf")
                    .join("settings.json")
            )
        );
    }
}

#[test]
fn service_path_and_load_are_reusable() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let service = service_at(&path);
    assert_eq!(service.path(), path);

    write_file(&path, r#"{ "itemsPerRow": 7 }"#);
    let first = service.load();
    let second = service.load();

    assert_eq!(first.items_per_row, 7);
    assert_eq!(first, second);
}
