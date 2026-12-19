//! Headless Rune integration tests for Spike 5.
//!
//! They use Rune's synthetic drop entry points (`Runtime::drag_files` / `drop_files` /
//! `drag_files_leave`, i.e. the same mechanism as the headless `--script` `drag_files` /
//! `drop_files` events) to exercise the real Rune event pipeline, element tree and handlers.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::{App, AppSpec, Env, FileDialogKind, PathAction, PathRequest, Runtime};
use spike_drag_drop::activation::ActivationMode;
use spike_drag_drop::{AppState, SCENES, WINDOW_SIZE, WINDOW_TITLE, poll_app, view};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct Fixture {
    root: PathBuf,
    still: PathBuf,
    album: PathBuf,
    notes: PathBuf,
    missing: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "frameshelf-drag-drop-headless-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let album = root.join("album");
        let sub = album.join("sub");
        let deep = sub.join("deep");
        let empty = album.join("empty-sub");
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(&empty).unwrap();
        let still = root.join("still.png");
        fs::write(&still, b"png").unwrap();
        fs::write(album.join("cover.jpg"), b"jpg").unwrap();
        fs::write(album.join("readme.txt"), b"txt").unwrap();
        fs::write(album.join("UPPER.JPG"), b"jpg").unwrap();
        fs::write(sub.join("clip.mp4"), b"mp4").unwrap();
        fs::write(deep.join("extra.webp"), b"webp").unwrap();
        let notes = root.join("notes.txt");
        fs::write(&notes, b"txt").unwrap();
        let missing = root.join("missing.png");
        Self {
            root,
            still,
            album,
            notes,
            missing,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Builds a headless runtime through `App::headless_runtime` so `AppSpec::poll` is installed
/// exactly as it is in the real windowed app.
fn runtime() -> Runtime<AppState> {
    let state = AppState {
        activation_mode: ActivationMode::Auto,
        ..AppState::default()
    };
    let spec = AppSpec::<AppState> {
        scenes: SCENES,
        poll: Some(poll_app),
        ..AppSpec::new(WINDOW_TITLE, WINDOW_SIZE, AppState::default, view)
    };
    let mut rt = App::new(spec)
        .with_state(state)
        .headless_runtime(WINDOW_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn zone_center(rt: &Runtime<AppState>) -> (f32, f32) {
    rt.find("drop-zone").expect("drop-zone exists")
}

fn text_exists(rt: &Runtime<AppState>, needle: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.text)
        .any(|t| t.contains(needle))
}

fn exact_text_exists(rt: &Runtime<AppState>, needle: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.text)
        .any(|t| t == needle)
}

fn element_fill(rt: &Runtime<AppState>, key: &str) -> rune::Color {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.fill)
        .unwrap_or_else(|| panic!("missing element {key}"))
}

#[test]
fn hover_highlight_overlay_and_rejected_overlay() {
    let fx = Fixture::new("hover");
    let mut rt = runtime();
    let before_fill = element_fill(&rt, "drop-zone");
    assert!(rt.find("drop-overlay").is_none());

    let at = zone_center(&rt);
    rt.drag_files(vec![fx.still.clone(), fx.album.clone()], Some(at));
    rt.frame(1.0 / 60.0);

    assert!(rt.state.drop_over, "dropping accepted paths sets drop_over");
    assert!(!rt.state.rejected_over);
    assert_eq!(
        rt.state.hover_paths,
        vec![fx.still.clone(), fx.album.clone()]
    );
    assert!(
        rt.find("drop-overlay").is_some(),
        "highlight overlay is mounted"
    );
    assert!(rt.presented("drop-overlay").is_some());
    assert!(text_exists(&rt, "松开以导入"));
    assert_ne!(
        before_fill,
        element_fill(&rt, "drop-zone"),
        "drop-zone fill highlights while hovering"
    );

    // Move the drag to a rejected-only payload: accepts_drag refuses, rejected overlay shows.
    rt.drag_files(vec![fx.notes.clone(), fx.missing.clone()], Some(at));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.drop_over);
    assert!(rt.state.rejected_over);
    assert!(rt.find("drop-overlay").is_none());
    assert!(rt.find("drop-rejected-overlay").is_some());
    assert!(text_exists(&rt, "不支持的投放内容"));

    // Leaving clears both overlays.
    rt.drag_files_leave();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.drop_over);
    assert!(!rt.state.rejected_over);
    assert!(rt.find("drop-rejected-overlay").is_none());
}

#[test]
fn drop_callback_returns_immediately_and_next_turn_opens_import_window() {
    let fx = Fixture::new("timing");
    let mut rt = runtime();
    let at = zone_center(&rt);

    let dropped = vec![
        fx.still.clone(),
        fx.album.clone(),
        fx.notes.clone(),
        fx.still.clone(), // duplicate, case-insensitive dedupe keeps the first
        fx.missing.clone(),
    ];
    rt.drop_files(dropped, Some(at));
    // Frame that delivers the drop: on_drop_files runs here.
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.drop_trace.len(), 1);
    let trace = rt.state.drop_trace[0].clone();
    assert_eq!(trace.received, 5);
    assert_eq!(trace.accepted, vec![fx.still.clone(), fx.album.clone()]);
    assert_eq!(trace.rejected, 3);
    assert!(
        trace.body_micros < 100_000,
        "callback body should be tiny, took {} us",
        trace.body_micros
    );
    assert!(
        rt.state.pending_drop.is_some(),
        "work is queued for the next turn"
    );
    assert_eq!(
        rt.state.deferred_runs, 0,
        "no native work inside the drop turn"
    );
    assert!(
        !rt.state.import_open,
        "import window must not open in the drop turn"
    );
    assert!(
        rt.state.import_entries.is_empty(),
        "folder scan is deferred"
    );
    assert!(rt.find("import-window").is_none());
    assert!(text_exists(&rt, "等待下一轮消息循环"));

    // Next message-loop frame: deferred activation + import window open.
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.deferred_runs, 1);
    assert!(rt.state.pending_drop.is_none());
    assert!(rt.state.import_open);
    assert!(rt.find("import-window").is_some());
    assert!(rt.find("import-confirm").is_some());
    assert!(rt.find("import-cancel").is_some());
    assert_eq!(
        rt.state.import_roots,
        vec![fx.still.clone(), fx.album.clone()]
    );
    assert_eq!(
        rt.state
            .import_entries
            .iter()
            .map(|e| e.relative_display())
            .collect::<Vec<_>>(),
        vec![
            "still.png",
            "album",
            "album\\empty-sub",
            "album\\sub",
            "album\\sub\\deep",
            "album\\sub\\deep\\extra.webp",
            "album\\sub\\clip.mp4",
            "album\\cover.jpg",
            "album\\UPPER.JPG",
        ]
    );
    // Headless activation has no WindowHandle: the deferred turn reports it was skipped, not faked.
    let report = rt.state.last_activation.clone().expect("activation report");
    assert!(!report.had_window_handle);
    assert!(!report.win32_api_called);
    assert!(report.notes.iter().any(|n| n.contains("headless")));

    assert!(text_exists(&rt, "导入窗口：2 个根路径，共 9 项"));
    assert!(
        exact_text_exists(&rt, "      · extra.webp"),
        "nested file is indented by depth"
    );
    assert!(
        exact_text_exists(&rt, "album\\sub\\clip.mp4"),
        "relative path keeps subdirectories"
    );

    // Confirm adds the entries to the imported list and closes the import window.
    rt.click("import-confirm");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.import_open);
    assert!(rt.find("import-window").is_none());
    assert_eq!(rt.state.imported_roots.len(), 2);
    assert_eq!(rt.state.imported_entries, 9);
    assert!(text_exists(&rt, "已确认导入: 9 项"));
}

#[test]
fn cancel_closes_import_window_without_importing() {
    let fx = Fixture::new("cancel");
    let mut rt = runtime();
    rt.drop_files(vec![fx.still.clone()], Some(zone_center(&rt)));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.import_open);
    assert_eq!(rt.state.import_entries.len(), 1);

    rt.click("import-cancel");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.import_open);
    assert!(rt.find("import-window").is_none());
    assert_eq!(rt.state.imported_entries, 0);
    assert_eq!(rt.state.imported_roots.len(), 0);
    assert!(text_exists(&rt, "已取消导入窗口"));
}

#[test]
fn library_unavailable_refuses_drag_without_drop_callback() {
    let fx = Fixture::new("nolib");
    let mut rt = runtime();
    rt.click("toggle-library");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.library_ready);

    let at = zone_center(&rt);
    rt.drag_files(vec![fx.still.clone()], Some(at));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.drop_over);
    assert!(
        rt.state.rejected_over,
        "accepts_drag(false) shows rejected hover"
    );
    assert!(rt.find("drop-rejected-overlay").is_some());

    rt.drop_files(vec![fx.still.clone()], Some(at));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drop_trace.is_empty(), "on_drop_files must not run");
    assert!(rt.state.pending_drop.is_none());
    assert!(!rt.state.import_open);
    assert!(text_exists(&rt, "已拒绝投放"));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.import_open);
    assert_eq!(rt.state.deferred_runs, 0);
}

#[test]
fn open_file_and_open_folder_dialogs_are_async_and_picked_paths_open_import_window() {
    let fx = Fixture::new("dialogs");
    let mut rt = runtime();

    // Open-file dialog: request is queued after the press, callback arrives on a later frame.
    rt.click("open-file");
    rt.frame(1.0 / 60.0);
    let (kind, options) = rt.file_dialog().expect("open-file dialog requested");
    assert_eq!(kind, FileDialogKind::Open);
    assert_eq!(options.title, "选择媒体文件（FrameShelf Spike）");
    assert!(!options.filters.is_empty());
    assert!(!rt.state.import_open, "nothing picked yet");

    // Cancel: callback runs on the next frame, app stayed live in between.
    rt.resolve_file_dialog(None).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .dialog_note
            .as_deref()
            .unwrap_or("")
            .contains("已取消")
    );
    assert!(!rt.state.import_open);
    assert!(rt.state.import_entries.is_empty());

    // Pick a file.
    rt.click("open-file");
    rt.frame(1.0 / 60.0);
    assert!(rt.file_dialog().is_some());
    rt.resolve_file_dialog(Some(fx.still.clone())).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.import_open,
        "picked file is listed in the import window"
    );
    assert_eq!(rt.state.import_entries.len(), 1);
    assert_eq!(rt.state.import_entries[0].source, fx.still);
    rt.click("import-cancel");
    rt.frame(1.0 / 60.0);

    // Open-folder dialog.
    rt.click("open-folder");
    rt.frame(1.0 / 60.0);
    let (kind, options) = rt.file_dialog().expect("open-folder dialog requested");
    assert_eq!(kind, FileDialogKind::Folder);
    assert_eq!(options.title, "选择文件夹（FrameShelf Spike）");
    rt.resolve_file_dialog(Some(fx.album.clone())).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(rt.state.import_open);
    assert!(rt.find("import-window").is_some());
    let rels: Vec<String> = rt
        .state
        .import_entries
        .iter()
        .map(|e| e.relative_display())
        .collect();
    assert_eq!(
        rels,
        vec![
            "album",
            "album\\empty-sub",
            "album\\sub",
            "album\\sub\\deep",
            "album\\sub\\deep\\extra.webp",
            "album\\sub\\clip.mp4",
            "album\\cover.jpg",
            "album\\UPPER.JPG",
        ]
    );
}

#[test]
fn open_with_default_program_and_reveal_queue_path_requests() {
    let fx = Fixture::new("paths");
    let mut rt = runtime();
    rt.drop_files(vec![fx.still.clone()], Some(zone_center(&rt)));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.import_open);
    rt.click("import-cancel");
    rt.frame(1.0 / 60.0);

    rt.click("open-default");
    rt.frame(1.0 / 60.0);
    assert!(text_exists(&rt, "已请求默认程序打开"));
    rt.click("reveal");
    rt.frame(1.0 / 60.0);
    assert!(text_exists(&rt, "已请求在资源管理器中定位"));

    assert_eq!(
        rt.take_path_requests(),
        [
            PathRequest {
                path: fx.still.clone(),
                action: PathAction::Open,
            },
            PathRequest {
                path: fx.still.clone(),
                action: PathAction::Reveal,
            },
        ]
    );

    // Without any accepted path the buttons report an error status and queue nothing.
    let mut rt = runtime();
    rt.click("open-default");
    rt.frame(1.0 / 60.0);
    assert!(text_exists(&rt, "没有可打开的文件"));
    rt.click("reveal");
    rt.frame(1.0 / 60.0);
    assert!(rt.take_path_requests().is_empty());
    assert!(text_exists(&rt, "没有可定位的文件"));
}

#[test]
fn poll_is_the_only_place_that_runs_deferred_work() {
    // Direct check of poll_app's due-time gate using the real runtime clock.
    let fx = Fixture::new("poll-gate");
    let mut rt = runtime();
    rt.drop_files(vec![fx.still.clone()], Some(zone_center(&rt)));
    rt.frame(0.05);

    let pending = rt.state.pending_drop.clone().expect("pending");
    assert!((pending.due_at - pending.armed_at - 0.001).abs() < 1e-9);
    assert_eq!(
        rt.state.deferred_runs, 0,
        "same-frame follow-up poll must skip"
    );

    // Even a tiny positive frame step past due runs the deferred turn exactly once.
    rt.frame(0.05);
    assert_eq!(rt.state.deferred_runs, 1);
    assert!(rt.state.import_open);
    // Further frames must not repeat it.
    rt.frame(0.05);
    rt.frame(0.05);
    assert_eq!(rt.state.deferred_runs, 1);
}
