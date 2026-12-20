//! Headless UI tests for the light/dark theme switch in the top-right toolbar.

use std::sync::Arc;
use std::time::{Duration, Instant};

use frameshelf_core::models::{AppSettings, AppTheme};
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_ui::app_state::AppState;
use frameshelf_ui::services::AppServices;
use rune::tok;
use rune::{Env, Runtime};

const DT: f64 = 1.0 / 60.0;

fn runtime_with_size(state: AppState, env: Env, size: (f32, f32)) -> Runtime<AppState> {
    let spec = frameshelf_ui::app_spec("FrameShelf", size, AppState::default, Some((900.0, 480.0)));
    let mut rt = spec.with_state(state).headless_runtime(size, env);
    rt.frame(0.0);
    rt
}

fn runtime_with(state: AppState, env: Env) -> Runtime<AppState> {
    runtime_with_size(state, env, (1280.0, 800.0))
}

fn fill_of(rt: &Runtime<AppState>, key: &str) -> rune::Color {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("element {key} exists"))
        .fill
}

fn theme_button_label(rt: &Runtime<AppState>) -> String {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("toolbar-theme-toggle"))
        .and_then(|element| element.label)
        .expect("theme toggle exposes an accessible label")
}

#[test]
fn theme_toggle_is_top_right_and_switches_all_surfaces() {
    let mut rt = runtime_with(AppState::default(), Env::new(true, 1.0));
    assert!(rt.state.is_dark_theme());
    assert_eq!(rt.state.settings.theme, AppTheme::Dark);
    assert_eq!(fill_of(&rt, "main-window"), tok::theme(true).bg);
    assert_eq!(fill_of(&rt, "toolbar"), tok::theme(true).card);

    let (toggle_x, toggle_y) = rt.find("toolbar-theme-toggle").expect("toggle exists");
    let (about_x, _) = rt.find("toolbar-about").expect("about exists");
    assert!(
        toggle_x > about_x && toggle_x > 1280.0 - 80.0,
        "theme toggle should sit at the top-right edge: toggle_x={toggle_x}, about_x={about_x}"
    );
    assert!(toggle_y < 48.0, "theme toggle belongs to the toolbar");

    let button = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("toolbar-theme-toggle"))
        .unwrap();
    assert_eq!(button.role, "button");
    assert!(button.focusable);
    assert!(button.rect[2] <= 40.0 && button.rect[3] <= 40.0);
    assert_eq!(theme_button_label(&rt), "切换到亮色主题");

    // Dark -> Light.
    rt.click("toolbar-theme-toggle");
    rt.settle_all();
    rt.frame(DT);
    assert_eq!(rt.state.settings.theme, AppTheme::Light);
    assert!(!rt.state.is_dark_theme());
    assert_eq!(fill_of(&rt, "main-window"), tok::theme(false).bg);
    assert_eq!(fill_of(&rt, "toolbar"), tok::theme(false).card);
    assert_ne!(fill_of(&rt, "main-window"), tok::theme(true).bg);
    assert_eq!(fill_of(&rt, "status-bar"), tok::theme(false).card);
    assert_eq!(theme_button_label(&rt), "切换到暗色主题");
    assert!(
        rt.find("toolbar-theme-toggle").is_some(),
        "toggle remains available in light theme"
    );

    // Light -> Dark.
    rt.click("toolbar-theme-toggle");
    rt.settle_all();
    rt.frame(DT);
    assert_eq!(rt.state.settings.theme, AppTheme::Dark);
    assert_eq!(fill_of(&rt, "main-window"), tok::theme(true).bg);
    assert_eq!(fill_of(&rt, "toolbar"), tok::theme(true).card);
    assert_eq!(fill_of(&rt, "status-bar"), tok::theme(true).card);
    assert_eq!(theme_button_label(&rt), "切换到亮色主题");
}

#[test]
fn theme_remains_usable_at_minimum_window_width() {
    let rt = runtime_with_size(AppState::default(), Env::new(true, 1.0), (900.0, 480.0));
    let button = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("toolbar-theme-toggle"))
        .expect("theme toggle exists at narrow width");
    let right = button.rect[0] + button.rect[2];
    assert!(
        button.rect[0] >= 0.0 && right <= 900.0,
        "theme toggle must stay on screen: rect={:?}",
        button.rect
    );
    assert!(
        rt.find("toolbar-about")
            .is_some_and(|(x, _)| x < button.rect[0]),
        "about button stays left of the theme toggle"
    );
}

#[test]
fn stored_light_theme_is_applied_on_startup_even_when_system_is_dark() {
    let settings = AppSettings {
        theme: AppTheme::Light,
        ..Default::default()
    };
    let rt = runtime_with(
        AppState::new(settings, AppServices::default()),
        Env::new(true, 1.0),
    );

    assert!(!rt.state.is_dark_theme());
    assert_eq!(fill_of(&rt, "main-window"), tok::theme(false).bg);
    assert_eq!(fill_of(&rt, "toolbar"), tok::theme(false).card);
    assert_eq!(theme_button_label(&rt), "切换到暗色主题");
}

#[test]
fn theme_toggle_persists_and_is_restored_on_next_start() {
    let workspace = tempfile::tempdir().unwrap();
    let store = Arc::new(AppSettingsService::new(workspace.path().join("settings.json")).unwrap());
    let services = AppServices {
        settings_store: Some(Arc::clone(&store)),
        ..Default::default()
    };
    let mut rt = runtime_with(
        AppState::new(AppSettings::default(), services),
        Env::new(true, 1.0),
    );

    rt.click("toolbar-theme-toggle");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        rt.frame(DT);
        if store.load().theme == AppTheme::Light {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for theme to be persisted"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let saved_text = std::fs::read_to_string(store.path()).unwrap();
    assert!(saved_text.contains("\"theme\": \"light\""));

    let restored = store.load();
    assert_eq!(restored.theme, AppTheme::Light);
    let rt = runtime_with(
        AppState::new(restored, AppServices::default()),
        Env::new(true, 1.0),
    );
    assert_eq!(fill_of(&rt, "main-window"), tok::theme(false).bg);
}
