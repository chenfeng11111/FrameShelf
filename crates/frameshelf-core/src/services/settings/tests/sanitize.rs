use super::*;

#[test]
fn rating_note_round_trips_and_is_trimmed() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let service = service_at(&path);
    let mut settings = service.load();

    settings.rating_note = "  用来记录值得收藏的片子  ".to_string();
    service.save(&settings).unwrap();

    let loaded = service_at(&path).load();
    assert_eq!(loaded.rating_note, "用来记录值得收藏的片子");
}

#[test]
fn overlong_rating_note_is_truncated_when_loaded() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let note = "评".repeat(rating_note::MAX_LENGTH + 10);
    write_file(
        &path,
        &serde_json::to_string(&json!({ "ratingNote": note })).unwrap(),
    );

    let loaded = service_at(&path).load();

    assert_eq!(
        loaded.rating_note.encode_utf16().count(),
        rating_note::MAX_LENGTH
    );
    assert_eq!(loaded.rating_note.chars().count(), rating_note::MAX_LENGTH);
    assert_eq!(loaded.rating_note, "评".repeat(rating_note::MAX_LENGTH));
}

#[test]
fn loaded_values_are_clamped_and_sanitized() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{
              "windowWidth": 100,
              "windowHeight": 100,
              "windowLeft": 12.5,
              "windowTop": null,
              "windowMaximized": false,
              "leftColumnRatio": 0.001,
              "rightColumnRatio": 2,
              "leftTopRatio": 0.01,
              "rightTopRatio": 2,
              "itemsPerRow": 99,
              "playbackRate": 1.9,
              "playbackVolume": 150,
              "playbackMuted": true,
              "ffmpegPath": "",
              "thumbnailCacheLimitBytes": -5,
              "recentLibraries": [
                { "path": "C:\\Library", "name": "Library", "lastOpened": "2024-01-01T00:00:00+00:00" },
                { "path": "", "name": "ignored", "lastOpened": "2024-01-01T00:00:00+00:00" }
              ]
            }"#,
    );

    let loaded = service_at(&path).load();

    assert_eq!(loaded.window_width, 800.0);
    assert_eq!(loaded.window_height, 500.0);
    assert_eq!(loaded.window_left, Some(12.5));
    assert_eq!(loaded.window_top, None);
    assert_eq!(loaded.left_column_ratio, column_ratios::MIN_SIDE);
    assert_eq!(loaded.right_column_ratio, column_ratios::MAX_SIDE);
    assert_eq!(loaded.left_top_ratio, 0.15);
    assert_eq!(loaded.right_top_ratio, 0.85);
    assert_eq!(loaded.items_per_row, browse_zoom::MAX_ITEMS_PER_ROW);
    assert_eq!(loaded.playback_rate, 2.0);
    assert_eq!(loaded.playback_volume, 100);
    assert!(loaded.playback_muted);
    assert_eq!(
        loaded.thumbnail_cache_limit_bytes,
        AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
    );

    assert_eq!(loaded.recent_libraries.len(), 1);
    assert_eq!(loaded.recent_libraries[0].path, r"C:\Library");
}

#[test]
fn duplicate_preview_ratio_is_clamped() {
    for (stored, expected) in [("5", 0.75), ("-1", 0.15), ("0.4", 0.4)] {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            &format!(r#"{{ "duplicatePreviewRatio": {stored} }}"#),
        );

        let loaded = service_at(&path).load();

        assert!(
            (loaded.duplicate_preview_ratio - expected).abs() < 1e-6,
            "stored={stored}, actual={}",
            loaded.duplicate_preview_ratio
        );
    }
}

#[test]
fn duplicate_tolerance_is_snapped_to_offered_options() {
    for (stored, expected) in [
        ("0", 0),
        ("50", 50),
        ("75", 50),
        ("100", 100),
        ("200", 200),
        ("300", 200),
        ("500", 500),
        ("2000", 1000),
        ("60000", 1000),
    ] {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, &format!(r#"{{ "duplicateToleranceMs": {stored} }}"#));

        let loaded = service_at(&path).load();

        assert_eq!(loaded.duplicate_tolerance_ms, expected, "stored={stored}");
    }
}

#[test]
fn duplicate_picture_tolerance_is_snapped_to_offered_options() {
    for (stored, expected) in [
        ("90", 90),
        ("95", 95),
        ("100", 100),
        ("97", 95),
        ("93", 90),
        ("50", 90),
        ("0", 90),
        ("120", 100),
    ] {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            &format!(r#"{{ "duplicatePictureTolerancePercent": {stored} }}"#),
        );

        let loaded = service_at(&path).load();

        assert_eq!(
            loaded.duplicate_picture_tolerance_percent, expected,
            "stored={stored}"
        );
    }
}

#[test]
fn columns_that_would_collapse_the_middle_are_scaled_down() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{ "leftColumnRatio": 0.6, "rightColumnRatio": 0.6 }"#,
    );

    let loaded = service_at(&path).load();

    assert!(
        ((loaded.left_column_ratio + loaded.right_column_ratio)
            - (1.0 - column_ratios::MIN_MIDDLE))
            .abs()
            < 1e-6
    );
    assert!((loaded.left_column_ratio - loaded.right_column_ratio).abs() < 1e-6);
}

#[test]
fn dialog_sizes_round_trip() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let first = service_at(&path);
    let mut settings = first.load();
    settings.set_dialog_size(
        AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS,
        WindowSize {
            width: 1440.0,
            height: 960.0,
        },
    );
    settings.set_dialog_size(
        AppSettings::DIALOG_SIZE_MOVE_TO,
        WindowSize {
            width: 520.0,
            height: 600.0,
        },
    );

    first.save(&settings).unwrap();

    let second = service_at(&path).load();

    assert_eq!(second.dialog_sizes.len(), 2);
    let duplicate = second.dialog_size("duplicateVideos").unwrap();
    assert_eq!(duplicate.width, 1440.0);
    assert_eq!(duplicate.height, 960.0);
    let move_to = second.dialog_size("moveTo").unwrap();
    assert_eq!(move_to.width, 520.0);
    assert_eq!(move_to.height, 600.0);
    assert!(second.dialog_sizes.contains_key("duplicateVideos"));
    assert!(second.dialog_sizes.contains_key("moveTo"));
}

#[test]
fn unusable_dialog_sizes_are_dropped() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{
              "dialogSizes": {
                "duplicateVideos": { "width": 1440, "height": 960 },
                "": { "width": 700, "height": 500 },
                "  ": { "width": 700, "height": 500 },
                "zeroWidth": { "width": 0, "height": 900 },
                "zeroHeight": { "width": 1360, "height": 0 },
                "negative": { "width": -1360, "height": 900 },
                "absurd": { "width": 1000000000, "height": 900 }
              }
            }"#,
    );

    let loaded = service_at(&path).load();

    assert_eq!(loaded.dialog_sizes.len(), 1);
    assert!(loaded.contains_dialog_size("duplicateVideos"));
    let size = loaded.dialog_size("duplicateVideos").unwrap();
    assert_eq!(size.width, 1440.0);
    assert_eq!(size.height, 960.0);
}

#[test]
fn dialog_sizes_are_keyed_without_case() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let first = service_at(&path);
    let mut settings = first.load();
    settings.set_dialog_size(
        "duplicateVideos",
        WindowSize {
            width: 1440.0,
            height: 960.0,
        },
    );
    first.save(&settings).unwrap();

    let second = service_at(&path).load();

    assert!(second.contains_dialog_size("duplicatevideos"));
    assert_eq!(second.dialog_size("DUPLICATEVIDEOS").unwrap().width, 1440.0);
    assert!(second.dialog_sizes.contains_key("duplicateVideos"));
}

#[test]
fn dialog_size_sanitization_keeps_any_usable_key_and_trims_whitespace() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{
              "dialogSizes": {
                "  futureDialog  ": { "width": 640, "height": 480 },
                "duplicateVideos": { "width": 1440, "height": 960 }
              }
            }"#,
    );

    let loaded = service_at(&path).load();

    assert_eq!(loaded.dialog_sizes.len(), 2);
    assert!(loaded.dialog_sizes.contains_key("futureDialog"));
    assert!(loaded.contains_dialog_size("duplicateVideos"));
}

#[test]
fn null_reference_fields_follow_legacy_sanitization() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{ "ratingNote": null, "recentLibraries": null, "dialogSizes": null }"#,
    );
    let service = service_at(&path);

    let loaded = service.load();
    assert_eq!(loaded, AppSettings::default());
    assert!(path.exists());
    assert!(!bad_path_for(&path).exists());

    write_file(
        &path,
        r#"{
              "recentLibraries": [
                null,
                { "path": null, "name": "ignored", "lastOpened": "2024-01-01T00:00:00+00:00" },
                { "path": "C:\\Library", "name": null, "lastOpened": "2024-01-01T00:00:00+00:00" }
              ],
              "dialogSizes": {
                "duplicateVideos": null,
                "moveTo": { "width": 520, "height": 600 }
              }
            }"#,
    );

    let loaded = service.load();
    assert!(path.exists());
    assert!(!bad_path_for(&path).exists());
    assert_eq!(loaded.recent_libraries.len(), 1);
    assert_eq!(loaded.recent_libraries[0].path, r"C:\Library");
    assert_eq!(loaded.recent_libraries[0].name, "");
    assert_eq!(loaded.dialog_sizes.len(), 1);
    assert_eq!(loaded.dialog_size("moveTo").unwrap().width, 520.0);
}

#[test]
fn sanitize_handles_non_finite_and_extreme_values() {
    let mut settings = AppSettings {
        window_width: f64::NAN,
        window_height: f64::INFINITY,
        window_left: Some(f64::NAN),
        window_top: Some(f64::NEG_INFINITY),
        duplicate_preview_ratio: f64::NAN,
        duplicate_tolerance_ms: 250,
        duplicate_picture_tolerance_percent: 97,
        left_top_ratio: f64::INFINITY,
        right_top_ratio: f64::NAN,
        items_per_row: 1,
        playback_rate: 1.9,
        rating_note: "  备注  ".to_string(),
        thumbnail_cache_limit_bytes: -5,
        ..AppSettings::default()
    };

    sanitize(&mut settings);

    assert_eq!(settings.window_width, 1320.0);
    assert_eq!(settings.window_height, 840.0);
    assert_eq!(settings.window_left, None);
    assert_eq!(settings.window_top, None);
    assert_eq!(
        settings.duplicate_preview_ratio,
        AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
    );
    assert_eq!(settings.duplicate_tolerance_ms, 200);
    assert_eq!(settings.duplicate_picture_tolerance_percent, 95);
    assert_eq!(settings.left_top_ratio, 0.6);
    assert_eq!(settings.right_top_ratio, 0.6);
    assert_eq!(settings.items_per_row, 2);
    assert_eq!(settings.playback_rate, 2.0);
    assert_eq!(settings.rating_note, "备注");
    assert_eq!(
        settings.thumbnail_cache_limit_bytes,
        AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
    );

    let mut settings = AppSettings {
        window_width: -10.0,
        window_height: 0.0,
        window_left: Some(-12.0),
        window_top: Some(0.0),
        duplicate_preview_ratio: 100.0,
        duplicate_tolerance_ms: -99,
        duplicate_picture_tolerance_percent: -5,
        left_top_ratio: -1.0,
        right_top_ratio: 9.0,
        items_per_row: 99,
        playback_rate: 0.0,
        thumbnail_cache_limit_bytes: 0,
        ..AppSettings::default()
    };

    sanitize(&mut settings);

    assert_eq!(settings.window_width, 800.0);
    assert_eq!(settings.window_height, 500.0);
    assert_eq!(settings.window_left, Some(-12.0));
    assert_eq!(settings.window_top, Some(0.0));
    assert_eq!(settings.duplicate_preview_ratio, 0.75);
    assert_eq!(settings.duplicate_tolerance_ms, 0);
    assert_eq!(settings.duplicate_picture_tolerance_percent, 90);
    assert_eq!(settings.left_top_ratio, 0.15);
    assert_eq!(settings.right_top_ratio, 0.85);
    assert_eq!(settings.items_per_row, 10);
    assert_eq!(settings.playback_rate, 1.0);
    assert_eq!(settings.thumbnail_cache_limit_bytes, 0);
}
