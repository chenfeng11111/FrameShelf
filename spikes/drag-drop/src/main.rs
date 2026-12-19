//! Runnable Spike 5 demo: `cargo run --bin frameshelf-drag-drop`.
//!
//! Desktop run: open a window, drag files/folders from Explorer onto the drop zone. Headless
//! tooling built into debug Rune builds works too, e.g.
//! `cargo run --bin frameshelf-drag-drop -- --scene import --snap import.png`.
//!
//! Env hooks used by the verification scripts (not needed for normal use):
//! - `FS_DRAGDROP_LOG`: append-only event log path;
//! - `FS_ACTIVATION_MODE`: `auto` (default) | `rune` | `win32`;
//! - `FS_SPIKE_PROBE`: `open-file` | `open-folder` | `open-default` | `reveal` + optional
//!   `FS_SPIKE_PROBE_PATH`; triggers the matching action once after the window is ready.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rune::{App, AppSpec};
use spike_drag_drop::{
    AppState, SCENES, WINDOW_SIZE, WINDOW_TITLE, activation, log, poll_app, view,
};

static WINDOW_READY: AtomicBool = AtomicBool::new(false);

fn main() {
    let mode = activation::ActivationMode::from_env();
    log::log_line(format!(
        "app.start title={WINDOW_TITLE:?} activation_mode={}",
        mode.as_str()
    ));

    let spec = AppSpec::<AppState> {
        scenes: SCENES,
        poll: Some(poll_app),
        ..AppSpec::new(WINDOW_TITLE, WINDOW_SIZE, AppState::default, view)
    };

    let app = App::new(spec).on_ready(|handle| {
        activation::store_window_handle(handle);
        let hwnd = handle
            .with_raw_handle(|raw| match raw.as_raw() {
                rune::raw_window_handle::RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            })
            .ok()
            .flatten();
        log::log_line(format!(
            "app.on_ready hwnd={hwnd:?} activation_mode={}",
            activation::ActivationMode::from_env().as_str()
        ));
        WINDOW_READY.store(true, Ordering::Release);
    });

    if let Ok(probe) = std::env::var("FS_SPIKE_PROBE") {
        let probe = probe.trim().to_owned();
        if !probe.is_empty() {
            let probe_path = std::env::var_os("FS_SPIKE_PROBE_PATH").map(std::path::PathBuf::from);
            let handle = app.handle();
            std::thread::spawn(move || {
                for _ in 0..300 {
                    if WINDOW_READY.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if !WINDOW_READY.load(Ordering::Acquire) {
                    log::log_line("probe.not_ready");
                    return;
                }
                // Let the first frames paint before probing shell integration.
                std::thread::sleep(Duration::from_millis(1200));
                handle.update(move |s: &mut AppState, tx: &mut rune::Tx| {
                    log::log_line(format!("probe.trigger kind={probe} path={probe_path:?}"));
                    match probe.as_str() {
                        "open-file" => s.request_open_file(tx),
                        "open-folder" => s.request_open_folder(tx),
                        "open-default" => {
                            if let Some(path) = probe_path.clone() {
                                s.push_probe_action_path(path);
                            }
                            s.open_default_program(tx);
                        }
                        "reveal" => {
                            if let Some(path) = probe_path.clone() {
                                s.push_probe_action_path(path);
                            }
                            s.reveal_in_explorer(tx);
                        }
                        other => log::log_line(format!("probe.unknown kind={other}")),
                    }
                });
            });
        }
    }

    app.run();
}
