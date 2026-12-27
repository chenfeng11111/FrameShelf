//! 设置持久化：文件夹顺序、最近资源库与窗口位置记忆。

mod common;
use common::*;

use std::sync::Arc;

use frameshelf_core::models::MediaKind;
use frameshelf_core::rules::natural_sort::PortableNaturalComparer;
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_core::traits::LibraryBackend;
use frameshelf_ui::app_state::{AppState, FolderKey};
use frameshelf_ui::services::AppServices;

#[test]
fn settings_and_folders_order_persist_and_recent_libraries_update() {
    let mut fx = Fixture::new("设置库");
    fx.add_file("B/x.jpg", MediaKind::Image, b"b");
    fx.add_file("A/y.jpg", MediaKind::Image, b"a");
    let settings_path = fx._temp.path().join("settings.json");
    let settings_service = Arc::new(AppSettingsService::new(&settings_path).unwrap());
    let mut state = fx.state();
    state.app_services = AppServices {
        settings_store: Some(settings_service.clone()),
        name_comparer: Arc::new(PortableNaturalComparer),
        factory: state.app_services.factory.clone(),
        playback_backend: None,
        window_activator: None,
        shell_actions: None,
        update_backend: None,
    };
    // Sort top-level folders manually and pin B to top.
    state.pin_folder_to_top(&FolderKey::library("B"));
    state.persist_settings();
    assert_eq!(
        state.folder_tree.sort_mode,
        frameshelf_core::models::FolderSortMode::Manual
    );
    assert_eq!(
        state.folder_tree.manual_order.first().map(String::as_str),
        Some("B")
    );
    let mut rt = runtime_with(state);
    // Wait for recent library and folder order writes.
    wait_until(&mut rt, "settings saved", |_| {
        !settings_service.load().recent_libraries.is_empty()
    });
    let saved = settings_service.load();
    assert_eq!(saved.recent_libraries[0].name, "设置库");
    // Folder order saved in the library database.
    wait_until(&mut rt, "folder order saved", |_| {
        fx.store.get_folder_order().unwrap().mode == frameshelf_core::models::FolderSortMode::Manual
    });
    let order = fx.store.get_folder_order().unwrap();
    assert_eq!(order.mode, frameshelf_core::models::FolderSortMode::Manual);
    assert_eq!(order.folders.first().map(String::as_str), Some("B"));
}

#[test]
fn window_placement_round_trips_into_settings() {
    let mut state = AppState::default();
    let placement = rune::WindowPlacement {
        position: (150, 90),
        content_position: (150, 120),
        content_size: (1650, 1050),
        scale: 1.5,
        maximized: true,
        minimized: false,
        full_screen: false,
        restore: Some(((150, 90), (1500, 900))),
        display: Some(((0, 0), (2560, 1600))),
        work_area: Some(((0, 0), (2560, 1500))),
    };
    state.apply_window_placement(placement);
    assert!(state.settings.window_maximized);
    assert!((state.settings.window_width - 1000.0).abs() < 1e-3);
    assert!((state.settings.window_height - 600.0).abs() < 1e-3);
    assert!((state.settings.window_left.unwrap() - 100.0).abs() < 1e-3);
    assert!((state.settings.window_top.unwrap() - 60.0).abs() < 1e-3);
    assert!((state.layout.work_area.0 - 1706.6667).abs() < 0.1);

    let normal = rune::WindowPlacement {
        position: (300, 200),
        content_size: (1200, 750),
        scale: 1.0,
        maximized: false,
        restore: None,
        ..Default::default()
    };
    state.apply_window_placement(normal);
    assert!(!state.settings.window_maximized);
    assert_eq!(state.settings.window_width, 1200.0);
    assert_eq!(state.settings.window_height, 750.0);
    assert_eq!(state.settings.window_left, Some(300.0));
    assert_eq!(state.settings.window_top, Some(200.0));
}
