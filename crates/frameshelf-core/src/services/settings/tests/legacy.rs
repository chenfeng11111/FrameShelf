use super::*;

#[test]
fn legacy_pixel_column_widths_are_migrated_to_shares() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{
              "windowWidth": 1320,
              "windowHeight": 840,
              "leftColumnWidth": 300,
              "rightColumnWidth": 420
            }"#,
    );
    let service = service_at(&path);

    let settings = service.load();

    // 三列共同分配窗口宽度减去两个 5 px 分隔条后的空间。
    assert!((settings.left_column_ratio - 300.0 / 1310.0).abs() < 1e-9);
    assert!((settings.right_column_ratio - 420.0 / 1310.0).abs() < 1e-9);
    assert_eq!(settings.left_column_width, None);
    assert_eq!(settings.right_column_width, None);

    service.save(&settings).unwrap();

    let json = std::fs::read_to_string(&path).unwrap();
    assert!(!json.contains("leftColumnWidth"));
    assert!(!json.contains("rightColumnWidth"));
    assert!(json.contains("leftColumnRatio"));

    // 重新加载不应再发生变化。
    let reloaded = service.load();
    assert_eq!(reloaded, settings);
}

#[test]
fn legacy_fixture_loads_and_saves_without_legacy_width_fields() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(&path, LEGACY_FIXTURE);
    let service = service_at(&path);

    let settings = service.load();

    assert_eq!(settings.window_width, 1320.0);
    assert_eq!(settings.window_height, 840.0);
    assert_eq!(settings.window_left, Some(120.0));
    assert_eq!(settings.window_top, Some(80.0));
    assert!(!settings.window_maximized);
    assert!((settings.left_column_ratio - 0.229_007_633_587_786_25).abs() < 1e-9);
    assert!((settings.left_column_ratio - 300.0 / 1310.0).abs() < 1e-9);
    assert!((settings.right_column_ratio - 0.320_610_687_022_900_74).abs() < 1e-9);
    assert!((settings.right_column_ratio - 420.0 / 1310.0).abs() < 1e-9);
    assert_eq!(settings.left_column_width, None);
    assert_eq!(settings.right_column_width, None);
    assert_eq!(settings.duplicate_preview_ratio, 0.4);
    assert_eq!(settings.duplicate_tolerance_ms, 500);
    assert_eq!(settings.duplicate_picture_tolerance_percent, 90);
    assert_eq!(settings.left_top_ratio, 0.6);
    assert_eq!(settings.right_top_ratio, 0.6);
    assert_eq!(settings.items_per_row, 6);
    assert_eq!(settings.playback_rate, 1.5);
    assert_eq!(settings.rating_note, "周末重看清单：优先保留导演剪辑版");
    assert_eq!(settings.thumbnail_cache_limit_bytes, 1_073_741_824);

    assert_eq!(settings.recent_libraries.len(), 2);
    assert_eq!(
        settings.recent_libraries[0],
        RecentLibrary {
            path: r"C:\FrameShelfFixtures\示例资源库".to_string(),
            name: "示例资源库".to_string(),
            last_opened: "2026-12-18T10:15:30+00:00".to_string(),
        }
    );
    assert_eq!(
        settings.recent_libraries[1],
        RecentLibrary {
            path: r"D:\Media\家庭影像库".to_string(),
            name: "家庭影像库".to_string(),
            last_opened: "2026-12-10T08:05:00+00:00".to_string(),
        }
    );

    assert_eq!(settings.dialog_sizes.len(), 4);
    for key in AppSettings::DIALOG_SIZE_KEYS {
        assert!(settings.dialog_sizes.contains_key(key));
    }
    assert_eq!(
        settings.dialog_size("duplicateVideos"),
        Some(&WindowSize {
            width: 1440.0,
            height: 960.0,
        })
    );
    assert_eq!(
        settings.dialog_size("importMedia"),
        Some(&WindowSize {
            width: 900.0,
            height: 640.0,
        })
    );
    assert_eq!(
        settings.dialog_size("moveTo"),
        Some(&WindowSize {
            width: 520.0,
            height: 600.0,
        })
    );
    assert_eq!(
        settings.dialog_size("tagPicker"),
        Some(&WindowSize {
            width: 560.0,
            height: 640.0,
        })
    );

    service.save(&settings).unwrap();

    let saved_text = std::fs::read_to_string(&path).unwrap();
    assert!(saved_text.starts_with("{\n  \"windowWidth\":"));
    assert!(!saved_text.contains("leftColumnWidth"));
    assert!(!saved_text.contains("rightColumnWidth"));

    let saved: Value = serde_json::from_str(&saved_text).unwrap();
    let object = saved.as_object().unwrap();
    assert_eq!(object.len(), 22);
    assert!(!object.contains_key("leftColumnWidth"));
    assert!(!object.contains_key("rightColumnWidth"));
    assert!(!object.contains_key("ffmpegPath"));
    assert_eq!(saved["windowWidth"].as_f64(), Some(1320.0));
    assert_eq!(saved["windowHeight"].as_f64(), Some(840.0));
    assert_eq!(saved["windowLeft"].as_f64(), Some(120.0));
    assert_eq!(saved["windowTop"].as_f64(), Some(80.0));
    assert_eq!(saved["windowMaximized"], json!(false));
    assert!((saved["leftColumnRatio"].as_f64().unwrap() - 300.0 / 1310.0).abs() < 1e-9);
    assert!((saved["rightColumnRatio"].as_f64().unwrap() - 420.0 / 1310.0).abs() < 1e-9);
    assert_eq!(saved["duplicatePreviewRatio"].as_f64(), Some(0.4));
    assert_eq!(saved["duplicateToleranceMs"].as_i64(), Some(500));
    assert_eq!(saved["duplicatePictureTolerancePercent"].as_i64(), Some(90));
    assert_eq!(saved["leftTopRatio"].as_f64(), Some(0.6));
    assert_eq!(saved["rightTopRatio"].as_f64(), Some(0.6));
    assert_eq!(saved["itemsPerRow"].as_i64(), Some(6));
    assert!(!object.contains_key("ffmpegPath"));
    assert_eq!(saved["playbackRate"].as_f64(), Some(1.5));
    assert_eq!(saved["playbackVolume"], json!(80));
    assert_eq!(saved["playbackMuted"], json!(false));
    assert_eq!(
        saved["ratingNote"],
        json!("周末重看清单：优先保留导演剪辑版")
    );
    assert_eq!(
        saved["thumbnailCacheLimitBytes"].as_i64(),
        Some(1_073_741_824)
    );
    assert_eq!(saved["theme"], json!("dark"));
    assert_eq!(saved["recentLibraries"].as_array().unwrap().len(), 2);
    assert_eq!(
        saved["recentLibraries"][0]["path"],
        json!(r"C:\FrameShelfFixtures\示例资源库")
    );
    assert_eq!(saved["recentLibraries"][0]["name"], json!("示例资源库"));
    assert_eq!(
        saved["recentLibraries"][0]["lastOpened"],
        json!("2026-12-18T10:15:30+00:00")
    );
    assert_eq!(
        saved["recentLibraries"][1]["path"],
        json!(r"D:\Media\家庭影像库")
    );
    assert_eq!(saved["recentLibraries"][1]["name"], json!("家庭影像库"));
    assert_eq!(
        saved["recentLibraries"][1]["lastOpened"],
        json!("2026-12-10T08:05:00+00:00")
    );
    assert_eq!(saved["dialogSizes"].as_object().unwrap().len(), 4);
    assert_eq!(
        saved["dialogSizes"]["duplicateVideos"],
        json!({ "width": 1440.0, "height": 960.0 })
    );
    assert_eq!(
        saved["dialogSizes"]["tagPicker"],
        json!({ "width": 560.0, "height": 640.0 })
    );

    let reloaded = service.load();
    assert_eq!(reloaded, settings);
}

#[test]
fn legacy_widths_override_existing_ratios_and_use_sanitized_window_width() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    write_file(
        &path,
        r#"{
              "windowWidth": 100,
              "leftColumnWidth": 300,
              "leftColumnRatio": 0.5,
              "rightColumnRatio": 0.25
            }"#,
    );

    let loaded = service_at(&path).load();

    assert_eq!(loaded.window_width, 800.0);
    assert!((loaded.left_column_ratio - 300.0 / 790.0).abs() < 1e-9);
    assert_eq!(loaded.right_column_ratio, 0.25);
    assert_eq!(loaded.left_column_width, None);
    assert_eq!(loaded.right_column_width, None);
}
