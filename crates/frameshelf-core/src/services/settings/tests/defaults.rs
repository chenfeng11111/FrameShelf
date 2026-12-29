use super::*;

#[test]
fn missing_file_loads_defaults() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let service = service_at(&path);

    let settings = service.load();

    assert_eq!(settings, AppSettings::default());
    assert_eq!(settings.window_width, 1320.0);
    assert_eq!(settings.window_height, 840.0);
    assert_eq!(settings.left_column_ratio, column_ratios::DEFAULT_LEFT);
    assert_eq!(settings.right_column_ratio, column_ratios::DEFAULT_RIGHT);
    assert_eq!(
        settings.duplicate_preview_ratio,
        AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
    );
    assert_eq!(
        settings.duplicate_tolerance_ms,
        duplicate_grouping::default_tolerance().tolerance_ms
    );
    assert_eq!(
        settings.duplicate_picture_tolerance_percent,
        duplicate_grouping::default_picture_tolerance().percent
    );
    assert_eq!(settings.items_per_row, browse_zoom::DEFAULT_ITEMS_PER_ROW);
    assert_eq!(settings.playback_rate, playback_rates::NORMAL);
    assert_eq!(
        settings.thumbnail_cache_limit_bytes,
        AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
    );
    assert!(settings.recent_libraries.is_empty());
    assert!(!path.exists(), "加载缺失文件不应创建它");
}

#[test]
fn defaults_match_rule_constants() {
    let defaults = AppSettings::default();

    assert_eq!(defaults.left_column_ratio, column_ratios::DEFAULT_LEFT);
    assert_eq!(defaults.right_column_ratio, column_ratios::DEFAULT_RIGHT);
    assert_eq!(defaults.items_per_row, browse_zoom::DEFAULT_ITEMS_PER_ROW);
    assert_eq!(defaults.playback_rate, playback_rates::NORMAL);
    assert_eq!(
        defaults.duplicate_tolerance_ms,
        duplicate_grouping::default_tolerance().tolerance_ms
    );
    assert_eq!(
        defaults.duplicate_picture_tolerance_percent,
        duplicate_grouping::default_picture_tolerance().percent
    );
    assert_eq!(
        defaults.duplicate_preview_ratio,
        AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
    );
    assert_eq!(
        defaults.thumbnail_cache_limit_bytes,
        AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
    );
    assert_eq!(defaults.window_width, 1320.0);
    assert_eq!(defaults.window_height, 840.0);
    assert_eq!(defaults.left_top_ratio, 0.6);
    assert_eq!(defaults.right_top_ratio, 0.6);
    assert_eq!(defaults.rating_note, "");
}

#[test]
fn missing_rating_note_loads_as_empty() {
    let workspace = tempdir().unwrap();
    let service = service_at(&workspace.path().join("settings.json"));

    let loaded = service.load();

    assert_eq!(loaded.rating_note, "");
}

#[test]
fn thumbnail_cache_limit_of_zero_is_kept_as_unlimited() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(&path, r#"{ "thumbnailCacheLimitBytes": 0 }"#);

    let loaded = service_at(&path).load();

    assert_eq!(loaded.thumbnail_cache_limit_bytes, 0);
}
