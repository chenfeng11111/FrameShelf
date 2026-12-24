//! Headless UI tests for the in-app update dialog states.

use frameshelf_ui::app_state::{
    AppState, DialogState, UpdateDialogState, UpdateDownloadDetail, UpdateInfoState,
};
use frameshelf_ui::services::UpdatePhase;
use rune::Env;

fn runtime_with(state: AppState) -> rune::Runtime<AppState> {
    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 800.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(state)
        .headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn info() -> UpdateInfoState {
    UpdateInfoState {
        version: "1.1.0".to_string(),
        notes: "修复若干问题\n新增功能".to_string(),
        pub_date: "2026-12-20T08:00:00Z".to_string(),
        size: 12 * 1024 * 1024,
    }
}

fn elem_text(rt: &rune::Runtime<AppState>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
}

#[test]
fn available_update_dialog_shows_notes_and_actions() {
    let mut state = AppState::default();
    state.dialog = Some(DialogState::Update(UpdateDialogState::Available {
        info: info(),
    }));
    let rt = runtime_with(state);
    assert!(rt.find("dialog-update").is_some());
    let version = elem_text(&rt, "update-version").unwrap_or_default();
    assert!(version.contains("v1.1.0"), "{version}");
    assert!(
        version.contains(&frameshelf_core::version::current_version_text()),
        "{version}"
    );
    let notes = elem_text(&rt, "update-notes").unwrap_or_default();
    assert!(notes.contains("修复若干问题"), "{notes}");
    assert!(rt.find("update-now").is_some());
    assert!(rt.find("update-later").is_some());
    assert!(rt.find("update-skip").is_some());
}

#[test]
fn downloading_and_ready_dialogs_render() {
    let mut state = AppState::default();
    state.dialog = Some(DialogState::Update(UpdateDialogState::Downloading {
        info: info(),
        downloaded: 6 * 1024 * 1024,
        total: 12 * 1024 * 1024,
    }));
    let rt = runtime_with(state);
    assert!(rt.find("update-progress").is_some());
    assert!(rt.find("update-cancel").is_some());
    assert!(
        elem_text(&rt, "update-progress-text")
            .unwrap_or_default()
            .contains("50%")
    );

    let mut state = AppState::default();
    state.dialog = Some(DialogState::Update(UpdateDialogState::Ready {
        info: info(),
    }));
    let rt = runtime_with(state);
    assert!(rt.find("update-install").is_some());
    assert!(rt.find("update-later").is_some());
}

#[test]
fn downloading_dialog_shows_incremental_size_and_speed() {
    let mut state = AppState::default();
    state.dialog = Some(DialogState::Update(UpdateDialogState::Downloading {
        info: UpdateInfoState {
            version: "1.2.0".to_string(),
            notes: String::new(),
            pub_date: String::new(),
            size: 80 * 1024 * 1024,
        },
        downloaded: 1024 * 1024,
        total: 2 * 1024 * 1024,
    }));
    state.update.download_detail = UpdateDownloadDetail {
        phase: UpdatePhase::Downloading,
        incremental: true,
        files_done: 1,
        files_total: 2,
        current_file: Some("frameshelf.exe".to_string()),
        reused_files: 12,
        changed_files: 2,
        speed_bps: 1024 * 1024,
    };
    let rt = runtime_with(state);
    let progress_text = elem_text(&rt, "update-progress-text").unwrap_or_default();
    assert!(progress_text.contains("1.0 MB / 2.0 MB"), "{progress_text}");
    assert!(progress_text.contains("50%"), "{progress_text}");
    assert!(progress_text.contains("1.0 MB/s"), "{progress_text}");
    assert!(!progress_text.contains("80.0 MB"), "{progress_text}");
    let detail = elem_text(&rt, "update-progress-detail").unwrap_or_default();
    assert!(detail.contains("增量更新"), "{detail}");
    assert!(detail.contains("复用 12 个"), "{detail}");
    assert!(detail.contains("frameshelf.exe"), "{detail}");
    let status = elem_text(&rt, "update-status").unwrap_or_default();
    assert!(status.contains("1/2 个变化文件"), "{status}");
}

#[test]
fn about_dialog_offers_check_update_button() {
    let mut rt = runtime_with(AppState::default());
    rt.click("toolbar-about");
    rt.frame(0.0);
    assert!(rt.find("dialog-message-extra").is_some());
    assert!(rt.find("dialog-message-ok").is_some());
}

#[test]
fn install_update_is_blocked_while_a_file_operation_is_running() {
    let mut state = AppState::default();
    state.dialog = Some(DialogState::Update(UpdateDialogState::Ready {
        info: info(),
    }));

    let guard = state.begin_file_op();
    assert_eq!(state.file_ops_active(), 1);

    state.install_update_now();

    // 仍停留在 Ready 并弹出提示：没有进入 Installing，更不会退出进程。
    assert!(matches!(
        state.dialog,
        Some(DialogState::Update(UpdateDialogState::Ready { .. }))
    ));
    let message = state.message.as_ref().expect("应提示有文件操作正在进行");
    assert!(message.message.contains("文件操作"), "{}", message.message);

    drop(guard);
    assert_eq!(state.file_ops_active(), 0);
}
