use super::*;

#[test]
fn recent_libraries_are_ordered_deduplicated_and_limited() {
    let workspace = tempdir().unwrap();
    let mut settings = service_at(&workspace.path().join("settings.json")).load();
    let mut libraries = Vec::new();

    for index in 1..=12 {
        let name = format!("库{index}");
        let library = library_in(&workspace, &name, &name);
        let now = format!("2026-12-19T08:30:{index:02}+00:00");
        add_recent_library(&mut settings, &library, now);
        libraries.push(library);
    }

    assert_eq!(settings.recent_libraries.len(), 10);
    assert_eq!(settings.recent_libraries[0].path, libraries[11].root_path());
    assert_eq!(settings.recent_libraries[9].path, libraries[2].root_path());

    add_recent_library(&mut settings, &libraries[4], "2026-12-19T09:00:00+00:00");

    assert_eq!(settings.recent_libraries.len(), 10);
    assert_eq!(settings.recent_libraries[0].path, libraries[4].root_path());
    assert_eq!(
        settings
            .recent_libraries
            .iter()
            .filter(|entry| equals_ignore_case(&entry.path, libraries[4].root_path()))
            .count(),
        1
    );

    remove_recent_library(&mut settings, &libraries[4].root_path().to_uppercase());

    assert!(
        !settings
            .recent_libraries
            .iter()
            .any(|entry| equals_ignore_case(&entry.path, libraries[4].root_path()))
    );
    assert_eq!(settings.recent_libraries.len(), 9);
}

#[test]
fn recent_library_uses_library_root_path_and_preserves_other_settings() {
    let workspace = tempdir().unwrap();
    let mut settings = service_at(&workspace.path().join("settings.json")).load();
    settings.window_width = 1500.0;
    let library = library_in(&workspace, "库", "库");

    add_recent_library(&mut settings, &library, NOW_ISO);

    assert_eq!(settings.recent_libraries[0].path, library.root_path());
    assert_eq!(settings.recent_libraries[0].name, "库");
    assert_eq!(settings.recent_libraries[0].last_opened, NOW_ISO);
    assert_ne!(settings.recent_libraries[0].last_opened, String::new());
    assert_eq!(settings.window_width, 1500.0);
}

#[test]
fn pure_recent_library_helpers_deduplicate_ignoring_case_and_ignore_blank_roots() {
    let root = r"C:\Media\Library";
    let mut settings = AppSettings::default();
    add_recent_library(
        &mut settings,
        &Library::new(root, "First"),
        "2026-12-19T08:00:00+00:00",
    );
    add_recent_library(
        &mut settings,
        &Library::new(r"D:\Media\Other", "Other"),
        "2026-12-19T08:01:00+00:00",
    );
    add_recent_library(
        &mut settings,
        &Library::new(r"c:\media\library", "Renamed"),
        "2026-12-19T08:02:00+00:00",
    );

    assert_eq!(settings.recent_libraries.len(), 2);
    assert_eq!(
        settings.recent_libraries[0].last_opened,
        "2026-12-19T08:02:00+00:00"
    );
    assert_eq!(settings.recent_libraries[0].name, "Renamed");

    let before = settings.clone();
    remove_recent_library(&mut settings, "");
    remove_recent_library(&mut settings, "   ");
    assert_eq!(settings, before);

    remove_recent_library(&mut settings, r"C:\MEDIA\LIBRARY");
    assert_eq!(settings.recent_libraries.len(), 1);
    assert_eq!(settings.recent_libraries[0].path, r"D:\Media\Other");
}

#[test]
fn recent_libraries_skip_blank_paths_and_keep_first_ten_on_load() {
    let workspace = tempdir().unwrap();
    let path = workspace.path().join("settings.json");
    let mut parts = vec![
        r#"{ "path": "   ", "name": "blank", "lastOpened": "2024-01-01T00:00:00+00:00" }"#
            .to_string(),
    ];
    for index in 0..12 {
        parts.push(format!(
                r#"{{ "path": "C:\\Lib{index}", "name": "Lib{index}", "lastOpened": "2024-01-01T00:00:00+00:00" }}"#
            ));
    }
    let json = format!(r#"{{ "recentLibraries": [{}] }}"#, parts.join(","));
    write_file(&path, &json);

    let loaded = service_at(&path).load();

    assert_eq!(loaded.recent_libraries.len(), 10);
    assert_eq!(loaded.recent_libraries[0].path, r"C:\Lib0");
    assert_eq!(loaded.recent_libraries[9].path, r"C:\Lib9");
    assert!(
        loaded
            .recent_libraries
            .iter()
            .all(|entry| entry.name != "blank")
    );
}
