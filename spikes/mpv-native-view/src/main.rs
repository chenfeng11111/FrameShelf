//! Phase 0 Spike 2: libmpv embedded in an app-created HWND hosted by Rune's `El::native_view`.
//!
//! Two independent player slots live in one Rune window:
//!   Player 0 = main preview, Player 1 = duplicate-check window (second instance simulation).
//!
//! Selection never creates mpv. Clicking "播放" (or the `play` script command) lazily creates
//! libmpv bound to the slot's app HWND (`wid=<hwnd>`), then issues `loadfile`.
//! `pause` only toggles the property, `stop` unloads the file, and `destroy` calls
//! `mpv_terminate_destroy` and destroys the app HWND.
//!
//! For automated verification (`scripts/verify.ps1`) the app watches `--cmd-file <path>`,
//! executes appended command lines on the UI thread from `AppSpec::poll`, and appends JSON
//! result/event lines to `--report <path>`.

mod mpv;
mod win;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::tok::{self, radius, type_};
use rune::{
    Align, App, AppSpec, Color, Cx, El, NativeView, PopupMenu, Side, Tx, col, el, oklch, row,
    text,
};

use mpv::{Mpv, MpvApi};
use win::{
    AppHwnd, client_size, is_window, parent_window, root_window, window_dpi, window_rect,
};

const PLAYER_COUNT: usize = 2;
const POLL_INTERVAL: Duration = Duration::from_millis(80);

// ---------------------------------------------------------------------------------------------
// CLI / config
// ---------------------------------------------------------------------------------------------

struct Config {
    dll: PathBuf,
    videos: Vec<PathBuf>,
    cmd_file: Option<PathBuf>,
    report: Option<PathBuf>,
    log_dir: PathBuf,
}

fn default_media_dir() -> PathBuf {
    std::env::temp_dir().join("opencode").join("mpv-native-view").join("media")
}

fn parse_args() -> Result<Config, String> {
    let mut dll_arg: Option<PathBuf> = None;
    let mut videos: Vec<PathBuf> = Vec::new();
    let mut cmd_file: Option<PathBuf> = None;
    let mut report: Option<PathBuf> = None;
    let mut log_dir: Option<PathBuf> = None;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let mut take_value = |name: &str| -> Result<String, String> {
            if let Some((_, value)) = arg.split_once('=') {
                return Ok(value.to_string());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        if arg == "--dll" || arg.starts_with("--dll=") {
            dll_arg = Some(PathBuf::from(take_value("--dll")?));
        } else if arg == "--media" || arg.starts_with("--media=") {
            // NOTE: not `--video`: Rune's debug tooling reserves `--video <out>` for headless
            // frame dumping and would swallow the app's own flag.
            videos.push(PathBuf::from(take_value("--media")?));
        } else if arg == "--cmd-file" || arg.starts_with("--cmd-file=") {
            cmd_file = Some(PathBuf::from(take_value("--cmd-file")?));
        } else if arg == "--report" || arg.starts_with("--report=") {
            report = Some(PathBuf::from(take_value("--report")?));
        } else if arg == "--log-dir" || arg.starts_with("--log-dir=") {
            log_dir = Some(PathBuf::from(take_value("--log-dir")?));
        } else if arg.starts_with("--") {
            // Unknown flags may belong to Rune's headless tooling; ignore them.
        }
        i += 1;
    }

    let dll = dll_arg
        .or_else(|| std::env::var_os("FRAMESHELF_LIBMPV_DLL").map(PathBuf::from))
        .or_else(|| std::env::var_os("FRAMESHELF_LIBMPV").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("target").join("libmpv").join("libmpv-2.dll"));

    if videos.is_empty() {
        let dir = default_media_dir();
        videos = vec![
            dir.join("clip.mp4"),
            dir.join("clip2.mkv"),
            dir.join("clip3.webm"),
        ];
    }

    let log_dir = log_dir.unwrap_or_else(|| {
        std::env::temp_dir()
            .join("opencode")
            .join("mpv-native-view")
            .join("logs")
    });

    Ok(Config {
        dll,
        videos,
        cmd_file,
        report,
        log_dir,
    })
}

// ---------------------------------------------------------------------------------------------
// Small JSON helpers
// ---------------------------------------------------------------------------------------------

fn jesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn jstr(s: &str) -> String {
    format!("\"{}\"", jesc(s))
}

fn jopt_str(s: &Option<String>) -> String {
    match s {
        Some(s) => jstr(s),
        None => "null".into(),
    }
}

fn jopt_bool(b: Option<bool>) -> String {
    match b {
        Some(true) => "true".into(),
        Some(false) => "false".into(),
        None => "null".into(),
    }
}

fn jopt_f64(v: Option<f64>) -> String {
    match v {
        Some(v) if v.is_finite() => format!("{v:.4}"),
        _ => "null".into(),
    }
}

// ---------------------------------------------------------------------------------------------
// Live player status
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct LiveStatus {
    loaded_path: Option<String>,
    pause: Option<bool>,
    time_pos: Option<f64>,
    duration: Option<f64>,
    speed: Option<f64>,
    volume: Option<f64>,
    mute: Option<bool>,
    idle: Option<bool>,
    eof: Option<bool>,
    vo_configured: Option<bool>,
    video_format: Option<String>,
    hwdec_current: Option<String>,
    audio_pitch_correction: Option<String>,
    af: Option<String>,
}

impl LiveStatus {
    fn empty() -> Self {
        Self {
            loaded_path: None,
            pause: None,
            time_pos: None,
            duration: None,
            speed: None,
            volume: None,
            mute: None,
            idle: None,
            eof: None,
            vo_configured: None,
            video_format: None,
            hwdec_current: None,
            audio_pitch_correction: None,
            af: None,
        }
    }

    fn read(mpv: &Mpv) -> Self {
        Self {
            loaded_path: mpv.get_property_string("path"),
            pause: mpv.get_property_flag("pause"),
            time_pos: mpv.get_property_double("time-pos"),
            duration: mpv.get_property_double("duration"),
            speed: mpv.get_property_double("speed"),
            volume: mpv.get_property_double("volume"),
            mute: mpv.get_property_flag("mute"),
            idle: mpv.get_property_flag("idle-active"),
            eof: mpv.get_property_flag("eof-reached"),
            vo_configured: mpv.get_property_flag("vo-configured"),
            video_format: mpv.get_property_string("video-format"),
            hwdec_current: mpv.get_property_string("hwdec-current"),
            audio_pitch_correction: mpv
                .get_property_string("options/audio-pitch-correction")
                .or_else(|| mpv.get_property_string("audio-pitch-correction")),
            af: mpv.get_property_string("af"),
        }
    }

    fn json_fields(&self) -> String {
        format!(
            "\"loaded_path\":{},\"pause\":{},\"time_pos\":{},\"duration\":{},\"speed\":{},\"volume\":{},\"mute\":{},\"idle\":{},\"eof\":{},\"vo_configured\":{},\"video_format\":{},\"hwdec_current\":{},\"audio_pitch_correction\":{},\"af\":{}",
            jopt_str(&self.loaded_path),
            jopt_bool(self.pause),
            jopt_f64(self.time_pos),
            jopt_f64(self.duration),
            jopt_f64(self.speed),
            jopt_f64(self.volume),
            jopt_bool(self.mute),
            jopt_bool(self.idle),
            jopt_bool(self.eof),
            jopt_bool(self.vo_configured),
            jopt_str(&self.video_format),
            jopt_str(&self.hwdec_current),
            jopt_str(&self.audio_pitch_correction),
            jopt_str(&self.af),
        )
    }
}

// ---------------------------------------------------------------------------------------------
// App state
// ---------------------------------------------------------------------------------------------

struct Panel {
    title: &'static str,
    // Drop order matters: mpv (terminate_destroy) -> app HWND (DestroyWindow) -> NativeView slot.
    mpv: Option<Mpv>,
    hwnd: Option<AppHwnd>,
    slot: NativeView,

    container_hwnd: isize,
    selected: usize,
    destroyed: bool,
    menu_open: bool,
    ui_note: String,
    last_error: Option<String>,
    snapshot: LiveStatus,
}

impl Panel {
    fn new(title: &'static str) -> Self {
        Self {
            title,
            mpv: None,
            hwnd: None,
            slot: NativeView::new(),
            container_hwnd: 0,
            selected: 0,
            destroyed: false,
            menu_open: false,
            ui_note: String::new(),
            last_error: None,
            snapshot: LiveStatus::empty(),
        }
    }
}

struct AppState {
    api: Rc<MpvApi>,
    videos: Vec<PathBuf>,
    panels: Vec<Panel>,
    report_path: Option<PathBuf>,
    cmd_file: Option<PathBuf>,
    cmd_processed: usize,
    log_dir: PathBuf,
    rune_scale: f32,
}

impl AppState {
    fn new(api: Rc<MpvApi>, cfg: &Config) -> Self {
        let _ = fs::create_dir_all(&cfg.log_dir);
        if let Some(report) = &cfg.report {
            if let Some(parent) = report.parent() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let state = Self {
            api,
            videos: cfg.videos.clone(),
            panels: vec![Panel::new("主预览 · Player A"), Panel::new("查重窗口 · Player B")],
            report_path: cfg.report.clone(),
            cmd_file: cfg.cmd_file.clone(),
            cmd_processed: 0,
            log_dir: cfg.log_dir.clone(),
            rune_scale: 1.0,
        };
        let videos_json = state
            .videos
            .iter()
            .map(|p| jstr(&p.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(",");
        let event = format!(
            "{{\"type\":\"event\",\"event\":\"startup\",\"pid\":{},\"client_api_version\":{},\"videos\":[{videos_json}]}}",
            std::process::id(),
            state.api.version()
        );
        state.report_line(&event);
        state
    }

    fn report_line(&self, line: &str) {
        let Some(path) = &self.report_path else { return };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }

    fn log_event(&self, event: &str, fields: &str) {
        let extra = if fields.is_empty() {
            String::new()
        } else {
            format!(",{fields}")
        };
        self.report_line(&format!(
            "{{\"type\":\"event\",\"event\":\"{}\"{extra}}}",
            jesc(event)
        ));
    }

    fn video_label(&self, index: usize) -> String {
        self.videos
            .get(index)
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("video {index}"))
    }

    /// Create the app-owned child HWND inside the Rune `NativeView` container once it is in a
    /// live window. Returns true when state changed.
    fn ensure_host(&mut self, i: usize) -> bool {
        let mut changed = false;
        let mut events: Vec<String> = Vec::new();
        {
            let p = &mut self.panels[i];
            if p.destroyed {
                return false;
            }
            if p.container_hwnd == 0 {
                if let Some(hwnd) = native_view_hwnd(&p.slot) {
                    p.container_hwnd = hwnd;
                    changed = true;
                    events.push(format!(
                        "{{\"type\":\"event\",\"event\":\"container_attached\",\"player\":{i},\"container_hwnd\":\"0x{hwnd:x}\"}}"
                    ));
                }
            }
            if let Some(h) = &p.hwnd {
                if !is_window(h.hwnd) {
                    p.hwnd = None;
                    changed = true;
                } else if p.container_hwnd != 0 && parent_window(h.hwnd) != p.container_hwnd {
                    // Container HWND is stable across unmount/remount; if Windows reparented the
                    // child (e.g. the container was recreated), recreate it under the new parent.
                    p.hwnd = None;
                    changed = true;
                }
            }
            if p.hwnd.is_none() && p.container_hwnd != 0 && p.slot.in_window() {
                match AppHwnd::new(p.container_hwnd) {
                    Ok(h) => {
                        let hwnd = h.hwnd;
                        p.hwnd = Some(h);
                        p.last_error = None;
                        changed = true;
                        let container = p.container_hwnd;
                        events.push(format!(
                            "{{\"type\":\"event\",\"event\":\"app_hwnd_created\",\"player\":{i},\"hwnd\":\"0x{hwnd:x}\",\"container_hwnd\":\"0x{container:x}\"}}"
                        ));
                    }
                    Err(err) => {
                        p.last_error = Some(format!("创建子窗口失败: {err}"));
                    }
                }
            }
        }
        for ev in events {
            self.report_line(&ev);
        }
        changed
    }

    fn refresh_snapshot(&mut self, i: usize) -> bool {
        let p = &mut self.panels[i];
        let new = match &p.mpv {
            Some(mpv) => LiveStatus::read(mpv),
            None => LiveStatus::empty(),
        };
        if new != p.snapshot {
            p.snapshot = new;
            true
        } else {
            false
        }
    }

    // ----- player actions -------------------------------------------------------------------

    fn select_video(&mut self, i: usize, video_index: usize) -> Result<(), String> {
        let video_index = self
            .videos
            .get(video_index)
            .map(|_| video_index)
            .ok_or_else(|| format!("video index {video_index} out of range"))?;
        let label = self.video_label(video_index);
        let p = &mut self.panels[i];
        p.selected = video_index;
        p.ui_note = format!("已选中 {label}（尚未创建 mpv）");
        p.last_error = None;
        Ok(())
    }

    fn play_target(&mut self, i: usize, target: Option<usize>, path_override: Option<&str>) -> Result<(), String> {
        if self.panels[i].destroyed {
            return Err("player destroyed; call restore first".into());
        }
        let (path, selected) = if let Some(path) = path_override {
            (PathBuf::from(path), None)
        } else {
            let idx = target.unwrap_or(self.panels[i].selected);
            let path = self
                .videos
                .get(idx)
                .cloned()
                .ok_or_else(|| format!("video index {idx} out of range"))?;
            (path, Some(idx))
        };
        if !path.is_file() {
            let msg = format!("media file not found: {}", path.display());
            self.panels[i].last_error = Some(msg.clone());
            return Err(msg);
        }
        if let Some(idx) = selected {
            self.panels[i].selected = idx;
        }
        let _ = self.ensure_host(i);
        let hwnd = self.panels[i]
            .hwnd
            .as_ref()
            .map(|h| h.hwnd)
            .ok_or_else(|| "app HWND not ready yet (NativeView container not attached)".to_string())?;

        if self.panels[i].mpv.is_none() {
            let log_path = self.log_dir.join(format!("player{i}.log"));
            match Mpv::create(self.api.clone(), hwnd, &log_path) {
                Ok(mpv) => {
                    let event = self.mpv_created_event(i, &mpv);
                    self.panels[i].mpv = Some(mpv);
                    self.report_line(&event);
                }
                Err(err) => {
                    let msg = format!("创建 mpv 失败: {err}");
                    self.panels[i].last_error = Some(msg.clone());
                    self.log_event("mpv_create_failed", &format!("\"player\":{i},\"error\":{}", jstr(&err)));
                    return Err(msg);
                }
            }
        }

        let path_str = path.to_string_lossy().into_owned();
        let result = {
            let mpv = self.panels[i].mpv.as_ref().expect("mpv just created");
            mpv.loadfile(&path_str).and_then(|_| {
                // Run title/speed defaults that belong to our UI contract.
                mpv.set_property_double("speed", 1.0)?;
                mpv.set_property_flag("mute", false)?;
                mpv.drain_events();
                Ok(())
            })
        };
        match result {
            Ok(()) => {
                self.panels[i].last_error = None;
                self.panels[i].ui_note = format!("loadfile {}", path_str);
                self.log_event(
                    "loadfile",
                    &format!(
                        "\"player\":{i},\"path\":{},\"wid\":\"0x{hwnd:x}\"",
                        jstr(&path_str)
                    ),
                );
                self.refresh_snapshot(i);
                Ok(())
            }
            Err(err) => {
                let msg = format!("loadfile 失败: {err}");
                self.panels[i].last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    fn mpv_created_event(&self, i: usize, mpv: &Mpv) -> String {
        let mut opts = Vec::new();
        for name in mpv::VERIFY_OPTIONS {
            let value = mpv.get_property_string(&format!("options/{name}"));
            opts.push(format!("\"{}\":{}", name, jopt_str(&value)));
        }
        let mpv_version = mpv.get_property_string("mpv-version");
        let ffmpeg_version = mpv.get_property_string("ffmpeg-version");
        format!(
            "{{\"type\":\"event\",\"event\":\"mpv_created\",\"player\":{i},\"wid\":\"0x{:x}\",\"client_api_version\":{},\"mpv_version\":{},\"ffmpeg_version\":{},\"options\":{{{}}}}}",
            mpv.wid,
            self.api.version(),
            jopt_str(&mpv_version),
            jopt_str(&ffmpeg_version),
            opts.join(",")
        )
    }

    fn with_mpv(&mut self, i: usize, f: impl FnOnce(&Mpv) -> Result<(), String>) -> Result<(), String> {
        if self.panels[i].destroyed {
            return Err("player destroyed".into());
        }
        let mpv = self.panels[i]
            .mpv
            .as_ref()
            .ok_or_else(|| "mpv not created yet (play first)".to_string())?;
        let res = f(mpv);
        if res.is_ok() {
            mpv.drain_events();
            self.panels[i].last_error = None;
        } else if let Err(err) = &res {
            self.panels[i].last_error = Some(err.clone());
        }
        self.refresh_snapshot(i);
        res
    }

    fn set_pause(&mut self, i: usize, pause: bool) -> Result<(), String> {
        self.with_mpv(i, |mpv| mpv.set_property_flag("pause", pause))
    }

    fn toggle_pause(&mut self, i: usize) -> Result<(), String> {
        let current = self.panels[i]
            .mpv
            .as_ref()
            .and_then(|m| m.get_property_flag("pause"))
            .unwrap_or(false);
        self.set_pause(i, !current)
    }

    fn stop(&mut self, i: usize) -> Result<(), String> {
        self.with_mpv(i, |mpv| mpv.stop())
    }

    fn seek_exact(&mut self, i: usize, seconds: f64) -> Result<(), String> {
        if !(seconds.is_finite() && seconds >= 0.0) {
            return Err(format!("invalid seek target {seconds}"));
        }
        self.with_mpv(i, |mpv| mpv.seek_absolute_exact(seconds))
    }

    fn set_speed(&mut self, i: usize, speed: f64) -> Result<(), String> {
        if !(0.5..=2.0).contains(&speed) {
            return Err(format!("speed {speed} out of UI range 0.5..=2.0"));
        }
        self.with_mpv(i, |mpv| mpv.set_property_double("speed", speed))
    }

    fn set_volume(&mut self, i: usize, volume: f64) -> Result<(), String> {
        if !(0.0..=100.0).contains(&volume) {
            return Err(format!("volume {volume} out of range 0..=100"));
        }
        self.with_mpv(i, |mpv| mpv.set_property_double("volume", volume))
    }

    fn set_mute(&mut self, i: usize, mute: bool) -> Result<(), String> {
        self.with_mpv(i, |mpv| mpv.set_property_flag("mute", mute))
    }

    fn adjust_volume(&mut self, i: usize, delta: f64) {
        let current = self.panels[i]
            .mpv
            .as_ref()
            .and_then(|m| m.get_property_double("volume"))
            .unwrap_or(80.0);
        let next = (current + delta).clamp(0.0, 100.0);
        let _ = self.set_volume(i, next);
    }

    fn toggle_mute(&mut self, i: usize) {
        let current = self.panels[i]
            .mpv
            .as_ref()
            .and_then(|m| m.get_property_flag("mute"))
            .unwrap_or(false);
        let _ = self.set_mute(i, !current);
    }

    fn toggle_menu(&mut self, i: usize) {
        let p = &mut self.panels[i];
        p.menu_open = !p.menu_open;
        p.ui_note = if p.menu_open {
            "Rune 窗口内下拉框已打开（锚定在标题栏按钮下方，向下覆盖视频顶部）".into()
        } else {
            "Rune 窗口内下拉框已关闭".into()
        };
    }

    fn close_menu_with(&mut self, i: usize, choice: &str) {
        let p = &mut self.panels[i];
        p.menu_open = false;
        p.ui_note = format!("下拉框选择: {choice}");
    }

    fn open_native_menu(&mut self, tx: &mut Tx, i: usize) {
        let menu = PopupMenu::picker(
            [
                ("a", "菜单项 A · 覆盖在视频上"),
                ("b", "菜单项 B · 第二项"),
                ("c", "菜单项 C · 第三项"),
            ],
            "a",
        );
        self.log_event("native_menu_request", &format!("\"player\":{i}"));
        tx.popup_menu(menu, format!("native-menu-{i}"), move |s: &mut AppState, picked, _tx| {
            let choice = picked.unwrap_or("(dismissed)").to_string();
            s.panels[i].ui_note = format!("原生菜单选择: {choice}");
            s.log_event(
                "native_menu_pick",
                &format!("\"player\":{i},\"picked\":{}", jopt_str(&picked.map(str::to_owned))),
            );
        });
    }

    /// Destroy one player: `mpv_terminate_destroy` first, then destroy the app HWND.
    fn destroy_player(&mut self, i: usize, reason: &str) -> Result<(bool, bool), String> {
        if self.panels[i].destroyed {
            return Err("player already destroyed".into());
        }
        let mut had_mpv = false;
        if let Some(mut mpv) = self.panels[i].mpv.take() {
            had_mpv = true;
            mpv.drain_events();
            mpv.terminate_destroy();
        }
        let mut had_hwnd = false;
        if let Some(hwnd) = self.panels[i].hwnd.take() {
            had_hwnd = true;
            drop(hwnd);
        }
        self.panels[i].destroyed = true;
        self.panels[i].menu_open = false;
        self.panels[i].snapshot = LiveStatus::empty();
        self.panels[i].ui_note = "播放器已销毁".into();
        self.panels[i].last_error = None;
        self.log_event(
            "destroy_player",
            &format!(
                "\"player\":{i},\"reason\":{},\"had_mpv\":{had_mpv},\"had_hwnd\":{had_hwnd},\"mpv_terminate_destroy\":{had_mpv}",
                jstr(reason)
            ),
        );
        Ok((had_mpv, had_hwnd))
    }

    fn restore_player(&mut self, i: usize) -> Result<(), String> {
        let p = &mut self.panels[i];
        if !p.destroyed {
            return Err("player is not destroyed".into());
        }
        p.destroyed = false;
        p.menu_open = false;
        p.snapshot = LiveStatus::empty();
        p.last_error = None;
        p.ui_note = "播放器已重建（容器槽复用，等待下一次播放创建 mpv）".into();
        self.log_event("restore_player", &format!("\"player\":{i}"));
        Ok(())
    }

    fn shutdown_all(&mut self, reason: &str) -> usize {
        let mut count = 0usize;
        for i in 0..self.panels.len() {
            if let Some(mut mpv) = self.panels[i].mpv.take() {
                mpv.drain_events();
                mpv.terminate_destroy();
                count += 1;
            }
            if let Some(hwnd) = self.panels[i].hwnd.take() {
                drop(hwnd);
                count += 1;
            }
            self.panels[i].snapshot = LiveStatus::empty();
        }
        if count > 0 {
            self.log_event(
                "shutdown_players",
                &format!("\"reason\":{},\"released\":{count}", jstr(reason)),
            );
        }
        count
    }

    // ----- JSON status / rects --------------------------------------------------------------

    fn panel_fields(&self, i: usize) -> String {
        let p = &self.panels[i];
        let live = p.mpv.as_ref().map(LiveStatus::read).unwrap_or_else(LiveStatus::empty);
        let hwnd_rect = p.hwnd.as_ref().and_then(|h| window_rect(h.hwnd));
        let hwnd_rect_json = match hwnd_rect {
            Some(r) => format!(
                "{{\"left\":{},\"top\":{},\"right\":{},\"bottom\":{},\"width\":{},\"height\":{}}}",
                r.left,
                r.top,
                r.right,
                r.bottom,
                r.width(),
                r.height()
            ),
            None => "null".into(),
        };
        let hwnd_parent = p.hwnd.as_ref().map(|h| parent_window(h.hwnd)).unwrap_or(0);
        let client = p
            .hwnd
            .as_ref()
            .and_then(|h| client_size(h.hwnd))
            .map(|(w, h)| format!("[{w},{h}]"))
            .unwrap_or_else(|| "null".into());
        let root = p.hwnd.as_ref().map(|h| root_window(h.hwnd)).unwrap_or(0);
        format!(
            "\"player\":{i},\"title\":{},\"destroyed\":{},\"mpv_created\":{},\"selected\":{},\"selected_label\":{},\"selected_path\":{},\"hwnd\":{},\"container_hwnd\":{},\"hwnd_parent_matches_container\":{},\"hwnd_client\":{client},\"hwnd_rect\":{hwnd_rect_json},\"root_hwnd_of_panel\":{},\"root_dpi\":{},\"menu_open\":{},{},\"ui_note\":{},\"last_error\":{}",
            jstr(p.title),
            p.destroyed,
            p.mpv.is_some(),
            p.selected,
            jstr(&self.video_label(p.selected)),
            jstr(&self.videos.get(p.selected).map(|v| v.to_string_lossy().into_owned()).unwrap_or_default()),
            jstr(&if let Some(h) = &p.hwnd { format!("0x{:x}", h.hwnd) } else { String::new() }),
            jstr(&format!("0x{:x}", p.container_hwnd)),
            if p.hwnd.is_some() && hwnd_parent == p.container_hwnd { "true" } else { "false" },
            jstr(&format!("0x{root:x}")),
            if root != 0 { window_dpi(root) } else { 0 },
            p.menu_open,
            live.json_fields(),
            jstr(&p.ui_note),
            jopt_str(&p.last_error),
        )
    }

    fn window_fields(&self) -> String {
        // Find any live panel HWND to locate the Rune top-level window.
        let mut top = 0isize;
        for p in &self.panels {
            if let Some(h) = &p.hwnd {
                top = root_window(h.hwnd);
                if top != 0 {
                    break;
                }
            }
        }
        if top == 0 {
            for p in &self.panels {
                if p.container_hwnd != 0 {
                    top = root_window(p.container_hwnd);
                    if top != 0 {
                        break;
                    }
                }
            }
        }
        let rect = window_rect(top);
        let client = client_size(top);
        let rect_json = match rect {
            Some(r) => format!(
                "{{\"left\":{},\"top\":{},\"right\":{},\"bottom\":{},\"width\":{},\"height\":{}}}",
                r.left, r.top, r.right, r.bottom, r.width(), r.height()
            ),
            None => "null".into(),
        };
        let client_json = client
            .map(|(w, h)| format!("[{w},{h}]"))
            .unwrap_or_else(|| "null".into());
        format!(
            "\"window\":{{\"hwnd\":{},\"rect\":{rect_json},\"client\":{client_json},\"dpi\":{},\"rune_scale\":{:.4}}}",
            jstr(&format!("0x{top:x}")),
            if top != 0 { window_dpi(top) } else { 0 },
            self.rune_scale
        )
    }

    // ----- scripted command file ------------------------------------------------------------

    fn process_commands(&mut self, tx: &mut Tx) -> bool {
        let Some(path) = self.cmd_file.clone() else { return false };
        let Ok(content) = fs::read_to_string(&path) else { return false };
        let lines: Vec<String> = content.lines().map(str::to_string).collect();
        if lines.len() <= self.cmd_processed {
            return false;
        }
        let new_lines = lines[self.cmd_processed..].to_vec();
        self.cmd_processed = lines.len();
        let mut changed = false;
        for line in new_lines {
            let line = line.trim().to_string();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            self.execute_command(&line, tx);
            changed = true;
        }
        changed
    }

    fn execute_command(&mut self, line: &str, tx: &mut Tx) {
        let mut split = line.splitn(3, ' ');
        let cmd = split.next().unwrap_or("").trim();
        let a1 = split.next().unwrap_or("").trim();
        let rest = split.next().unwrap_or("").trim();

        let result: Result<String, String> = match cmd {
            "ping" => Ok("\"pong\":true".into()),
            "status" => self.cmd_status(a1),
            "rects" => Ok(format!("{}", self.rects_json())),
            "select" => self.cmd_select(a1, rest),
            "play" => self.cmd_play(a1, rest),
            "pause" => self.cmd_pause(a1, rest),
            "stop" => self.cmd_simple_player(a1, |s, i| s.stop(i)),
            "seek" => self.cmd_seek(a1, rest),
            "speed" => self.cmd_speed(a1, rest),
            "volume" => self.cmd_volume(a1, rest),
            "mute" => self.cmd_mute(a1, rest),
            "destroy" => self.cmd_destroy(a1),
            "restore" => self.cmd_restore(a1),
            "menu" => self.cmd_menu(a1, rest),
            "native-menu" => self.cmd_native_menu(a1, tx),
            "dump-options" => self.cmd_dump_options(a1),
            "quit" => {
                let released = self.shutdown_all("quit command");
                tx.quit();
                Ok(format!("\"quitting\":true,\"released\":{released}"))
            }
            other => Err(format!("unknown command: {other}")),
        };

        match result {
            Ok(extra) => {
                let extra = if extra.is_empty() {
                    String::new()
                } else {
                    format!(",{extra}")
                };
                self.report_line(&format!(
                    "{{\"type\":\"result\",\"cmd\":{},\"ok\":true,\"line\":{}{extra}}}",
                    jstr(cmd),
                    jstr(line)
                ));
            }
            Err(err) => {
                self.report_line(&format!(
                    "{{\"type\":\"result\",\"cmd\":{},\"ok\":false,\"line\":{},\"error\":{}}}",
                    jstr(cmd),
                    jstr(line),
                    jstr(&err)
                ));
            }
        }
    }

    fn parse_player(a1: &str) -> Result<usize, String> {
        let i: usize = a1
            .parse()
            .map_err(|_| format!("invalid player index {a1:?}"))?;
        if i >= PLAYER_COUNT {
            return Err(format!("player index {i} out of range"));
        }
        Ok(i)
    }

    fn cmd_status(&self, a1: &str) -> Result<String, String> {
        if a1.is_empty() {
            let players = (0..PLAYER_COUNT)
                .map(|i| format!("{{{}}}", self.panel_fields(i)))
                .collect::<Vec<_>>()
                .join(",");
            Ok(format!("{},\"players\":[{players}]", self.window_fields()))
        } else {
            let i = Self::parse_player(a1)?;
            Ok(format!(
                "{},\"players\":[{{{}}}]",
                self.window_fields(),
                self.panel_fields(i)
            ))
        }
    }

    fn rects_json(&self) -> String {
        let players = (0..PLAYER_COUNT)
            .map(|i| {
                let p = &self.panels[i];
                let hwnd_rect = p.hwnd.as_ref().and_then(|h| window_rect(h.hwnd));
                let container_rect = window_rect(p.container_hwnd);
                let hwnd_json = hwnd_rect
                    .map(|r| {
                        format!(
                            "{{\"left\":{},\"top\":{},\"width\":{},\"height\":{}}}",
                            r.left,
                            r.top,
                            r.width(),
                            r.height()
                        )
                    })
                    .unwrap_or_else(|| "null".into());
                let container_json = container_rect
                    .map(|r| {
                        format!(
                            "{{\"left\":{},\"top\":{},\"width\":{},\"height\":{}}}",
                            r.left,
                            r.top,
                            r.width(),
                            r.height()
                        )
                    })
                    .unwrap_or_else(|| "null".into());
                let client = p
                    .hwnd
                    .as_ref()
                    .and_then(|h| client_size(h.hwnd))
                    .map(|(w, h)| format!("[{w},{h}]"))
                    .unwrap_or_else(|| "null".into());
                format!(
                    "{{\"player\":{i},\"destroyed\":{},\"hwnd\":{},\"container_hwnd\":{},\"hwnd_rect\":{hwnd_json},\"container_rect\":{container_json},\"hwnd_client\":{client}}}",
                    p.destroyed,
                    jstr(&p.hwnd.as_ref().map(|h| format!("0x{:x}", h.hwnd)).unwrap_or_default()),
                    jstr(&format!("0x{:x}", p.container_hwnd)),
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{},\"rects\":{{\"rune_scale\":{:.4},\"players\":[{players}]}}",
            self.window_fields(),
            self.rune_scale
        )
    }

    fn cmd_select(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let idx: usize = rest
            .parse()
            .map_err(|_| format!("invalid video index {rest:?}"))?;
        self.select_video(i, idx)?;
        Ok(format!(
            "\"player\":{i},\"selected\":{idx},\"mpv_created\":{}",
            self.panels[i].mpv.is_some()
        ))
    }

    fn cmd_play(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let (target, override_path) = if rest.is_empty() {
            (None, None)
        } else if let Ok(idx) = rest.parse::<usize>() {
            (Some(idx), None)
        } else {
            (None, Some(rest))
        };
        self.play_target(i, target, override_path)?;
        Ok(format!(
            "\"player\":{i},\"status\":{{{}}}",
            self.panel_fields(i)
        ))
    }

    fn cmd_pause(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        match rest {
            "" | "toggle" => self.toggle_pause(i)?,
            "1" | "true" | "yes" | "on" => self.set_pause(i, true)?,
            "0" | "false" | "no" | "off" => self.set_pause(i, false)?,
            other => return Err(format!("invalid pause argument {other:?}")),
        }
        Ok(format!("\"player\":{i},\"status\":{{{}}}", self.panel_fields(i)))
    }

    fn cmd_simple_player(
        &mut self,
        a1: &str,
        f: impl FnOnce(&mut Self, usize) -> Result<(), String>,
    ) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        f(self, i)?;
        Ok(format!("\"player\":{i},\"status\":{{{}}}", self.panel_fields(i)))
    }

    fn cmd_seek(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let seconds: f64 = rest
            .parse()
            .map_err(|_| format!("invalid seek target {rest:?}"))?;
        self.seek_exact(i, seconds)?;
        Ok(format!("\"player\":{i},\"status\":{{{}}}", self.panel_fields(i)))
    }

    fn cmd_speed(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let speed: f64 = rest
            .parse()
            .map_err(|_| format!("invalid speed {rest:?}"))?;
        self.set_speed(i, speed)?;
        Ok(format!("\"player\":{i},\"status\":{{{}}}", self.panel_fields(i)))
    }

    fn cmd_volume(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let volume: f64 = rest
            .parse()
            .map_err(|_| format!("invalid volume {rest:?}"))?;
        self.set_volume(i, volume)?;
        Ok(format!("\"player\":{i},\"status\":{{{}}}", self.panel_fields(i)))
    }

    fn cmd_mute(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let mute = match rest {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            other => return Err(format!("invalid mute argument {other:?}")),
        };
        self.set_mute(i, mute)?;
        Ok(format!("\"player\":{i},\"status\":{{{}}}", self.panel_fields(i)))
    }

    fn cmd_destroy(&mut self, a1: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let (had_mpv, had_hwnd) = self.destroy_player(i, "command")?;
        Ok(format!(
            "\"player\":{i},\"destroyed\":true,\"had_mpv\":{had_mpv},\"had_hwnd\":{had_hwnd},\"status\":{{{}}}",
            self.panel_fields(i)
        ))
    }

    fn cmd_restore(&mut self, a1: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        self.restore_player(i)?;
        Ok(format!("\"player\":{i},\"destroyed\":false"))
    }

    fn cmd_menu(&mut self, a1: &str, rest: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        match rest {
            "open" => self.panels[i].menu_open = true,
            "close" => self.panels[i].menu_open = false,
            "toggle" | "" => self.toggle_menu(i),
            other => return Err(format!("invalid menu action {other:?}")),
        }
        Ok(format!("\"player\":{i},\"menu_open\":{}", self.panels[i].menu_open))
    }

    fn cmd_native_menu(&mut self, a1: &str, tx: &mut Tx) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        if self.panels[i].destroyed {
            return Err("player destroyed".into());
        }
        self.open_native_menu(tx, i);
        Ok(format!("\"player\":{i},\"native_menu_requested\":true"))
    }

    fn cmd_dump_options(&self, a1: &str) -> Result<String, String> {
        let i = Self::parse_player(a1)?;
        let mpv = self.panels[i]
            .mpv
            .as_ref()
            .ok_or_else(|| "mpv not created yet".to_string())?;
        let mut opts = Vec::new();
        for name in mpv::VERIFY_OPTIONS {
            let value = mpv.get_property_string(&format!("options/{name}"));
            opts.push(format!("\"{}\":{}", name, jopt_str(&value)));
        }
        let mpv_version = mpv.get_property_string("mpv-version");
        let ffmpeg_version = mpv.get_property_string("ffmpeg-version");
        Ok(format!(
            "\"player\":{i},\"mpv_version\":{},\"ffmpeg_version\":{},\"options\":{{{}}}",
            jopt_str(&mpv_version),
            jopt_str(&ffmpeg_version),
            opts.join(",")
        ))
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        let n = self.shutdown_all("app state drop");
        if n > 0 {
            eprintln!("mpv-native-view: shutdown_all released {n} resources on drop");
        }
    }
}

fn native_view_hwnd(slot: &NativeView) -> Option<isize> {
    let handle = slot.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Poll hook
// ---------------------------------------------------------------------------------------------

fn poll(s: &mut AppState, _time: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    s.rune_scale = tx.scale();
    for i in 0..s.panels.len() {
        if s.ensure_host(i) {
            changed = true;
        }
        if let Some(mpv) = &s.panels[i].mpv {
            // Events/log lines are appended to the per-player log file.
            let _ = mpv.drain_events();
        }
        if s.refresh_snapshot(i) {
            changed = true;
        }
    }
    if s.process_commands(tx) {
        changed = true;
    }
    tx.wake_after(POLL_INTERVAL);
    changed
}

// ---------------------------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------------------------

struct Palette {
    t: tok::Theme,
    button: Color,
    button_text: Color,
    green: Color,
    orange: Color,
    red: Color,
    blue: Color,
    overlay: Color,
    overlay_text: Color,
    video_bg: Color,
}

fn palette() -> Palette {
    Palette {
        t: tok::theme(true),
        button: oklch(0.31, 0.012, 265.0),
        button_text: oklch(0.95, 0.003, 265.0),
        green: oklch(0.62, 0.15, 152.0),
        orange: oklch(0.72, 0.15, 65.0),
        red: oklch(0.62, 0.19, 24.0),
        blue: oklch(0.62, 0.16, 256.0),
        overlay: oklch(0.74, 0.19, 330.0),
        overlay_text: oklch(0.16, 0.01, 265.0),
        video_bg: oklch(0.08, 0.0, 0.0),
    }
}

fn button(key: String, label: &str, width: f32, fill: Color, fg: Color) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.to_string())
        .w(width)
        .h(28.0)
        .items_center()
        .justify_center()
        .fill(fill)
        .radius(radius::SM)
        .child(text(label).font(type_::LABEL).color(fg))
}

fn status_summary(s: &AppState, i: usize) -> String {
    let p = &s.panels[i];
    if p.destroyed {
        return "已销毁（mpv_terminate_destroy + 应用子 HWND 释放）".into();
    }
    if p.mpv.is_none() {
        return format!(
            "mpv 未创建 · 已选 {} · 点击「播放」才创建 mpv 并 loadfile",
            s.video_label(p.selected)
        );
    }
    let l = &p.snapshot;
    match &l.loaded_path {
        Some(path) => {
            let name = Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            format!(
                "播放 {name} · {:.2}/{:.2}s · 暂停={} · ×{} · 静音={} · af={}",
                l.time_pos.unwrap_or(-1.0),
                l.duration.unwrap_or(-1.0),
                if l.pause == Some(true) { "是" } else { "否" },
                l.speed.map(|v| format!("{v:.2}")).unwrap_or_else(|| "?".into()),
                if l.mute == Some(true) { "是" } else { "否" },
                l.af.clone().unwrap_or_else(|| "(-)".into()),
            )
        }
        None => format!(
            "空闲（文件已卸载）· ×{} · 音量={}",
            l.speed.map(|v| format!("{v:.2}")).unwrap_or_else(|| "1.00".into()),
            l.volume.map(|v| format!("{v:.0}")).unwrap_or_else(|| "80".into()),
        ),
    }
}

fn panel_el(s: &AppState, i: usize, pal: &Palette, dark: bool) -> El {
    let p = &s.panels[i];
    let t = pal.t;
    let accent = tok::accent(i, dark);

    // Title row: panel title + native popup menu button (anchors a Win32 menu that drops down
    // over the video area) + mpv creation badge.
    let title_row = row()
        .w_full()
        .h(30.0)
        .gap(8.0)
        .items_center()
        .child(
            text(p.title)
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            button(
                format!("native-menu-{i}"),
                "原生菜单 ▾",
                96.0,
                pal.button,
                pal.button_text,
            )
            .on_press(move |s: &mut AppState, tx: &mut Tx| s.open_native_menu(tx, i)),
        )
        .child(
            button(
                format!("menu-button-{i}"),
                if p.menu_open { "Rune 下拉框 ▴" } else { "Rune 下拉框 ▾" },
                112.0,
                if p.menu_open { pal.overlay } else { pal.button },
                if p.menu_open { pal.overlay_text } else { pal.button_text },
            )
            .on_press(move |s: &mut AppState| s.toggle_menu(i)),
        )
        .child(
            text(if p.destroyed {
                "状态: 已销毁".to_string()
            } else if p.mpv.is_some() {
                "状态: mpv 已创建".to_string()
            } else {
                "状态: mpv 未创建".to_string()
            })
            .font(type_::LABEL)
            .color(if p.mpv.is_some() { pal.green } else { t.text_secondary }),
        );

    // Video rectangle: Rune layouts this box; the NativeView container + app HWND fill it.
    // All controls live in sibling rows below this box (outside the video rectangle).
    let video: El = if p.destroyed {
        el()
            .key(format!("video-{i}"))
            .role("region")
            .label(format!("{} 视频区域（已销毁）", p.title))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .fill(t.bg)
            .border(1.0, t.control_off)
            .radius(radius::SM)
            .child(
                text("播放器已销毁 · 复用同一 NativeView 槽，等待「重建播放器」")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            )
    } else {
        el()
            .key(format!("video-{i}"))
            .role("region")
            .label(format!("{} 视频区域（libmpv 子 HWND）", p.title))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(pal.video_bg)
            .border(1.0, accent)
            .radius(radius::SM)
            .native_view(&p.slot)
    };

    // Row A: media selection. Selecting only changes state; mpv is NOT created here.
    let mut select_row = row()
        .w_full()
        .h(28.0)
        .gap(6.0)
        .items_center()
        .child(
            text("媒体:")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    for v in 0..s.videos.len() {
        let selected = p.selected == v;
        let label = format!("{}. {}", v + 1, s.video_label(v));
        let fill = if selected { accent } else { pal.button };
        select_row = select_row.child(
            button(
                format!("select-{i}-{v}"),
                &label,
                112.0,
                fill,
                pal.button_text,
            )
            .on_press(move |s: &mut AppState| {
                let _ = s.select_video(i, v);
            }),
        );
    }

    // Row B: transport controls (play lazily creates mpv, pause keeps it, stop unloads file).
    let transport = row()
        .w_full()
        .h(28.0)
        .gap(6.0)
        .items_center()
        .child(
            button(format!("play-{i}"), "▶ 播放", 66.0, pal.green, pal.button_text)
                .on_press(move |s: &mut AppState| {
                    let _ = s.play_target(i, None, None);
                }),
        )
        .child(
            button(format!("pause-{i}"), "⏸ 暂停/继续", 96.0, pal.orange, pal.button_text)
                .on_press(move |s: &mut AppState| {
                    let _ = s.toggle_pause(i);
                }),
        )
        .child(
            button(format!("stop-{i}"), "⏹ 停止", 66.0, pal.red, pal.button_text)
                .on_press(move |s: &mut AppState| {
                    let _ = s.stop(i);
                }),
        )
        .child(
            button(format!("seek-back-{i}"), "⏮ -5s", 60.0, pal.button, pal.button_text)
                .on_press(move |s: &mut AppState| {
                    let current = s.panels[i].snapshot.time_pos.unwrap_or(0.0);
                    let _ = s.seek_exact(i, (current - 5.0).max(0.0));
                }),
        )
        .child(
            button(format!("seek-fwd-{i}"), "⏭ +5s", 60.0, pal.button, pal.button_text)
                .on_press(move |s: &mut AppState| {
                    let current = s.panels[i].snapshot.time_pos.unwrap_or(0.0);
                    let _ = s.seek_exact(i, current + 5.0);
                }),
        )
        .child(
            button(
                format!("destroy-{i}"),
                if p.destroyed { "重建播放器" } else { "销毁播放器" },
                96.0,
                pal.button,
                pal.button_text,
            )
            .on_press(move |s: &mut AppState| {
                if s.panels[i].destroyed {
                    let _ = s.restore_player(i);
                } else {
                    let _ = s.destroy_player(i, "ui button");
                }
            }),
        );

    // Row C: speed 0.5x..2x + volume + mute.
    let mut speed_row = row()
        .w_full()
        .h(28.0)
        .gap(5.0)
        .items_center()
        .child(
            text("倍速:")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    for (label, value) in [
        ("0.5×", 0.5f64),
        ("0.75×", 0.75),
        ("1×", 1.0),
        ("1.25×", 1.25),
        ("1.5×", 1.5),
        ("2×", 2.0),
    ] {
        let selected = p
            .snapshot
            .speed
            .map(|s| (s - value).abs() < 0.001)
            .unwrap_or((value - 1.0).abs() < 0.001);
        let fill = if selected { pal.blue } else { pal.button };
        speed_row = speed_row.child(
            button(
                format!("speed-{i}-{}", (value * 100.0) as i32),
                label,
                46.0,
                fill,
                pal.button_text,
            )
            .on_press(move |s: &mut AppState| {
                let _ = s.set_speed(i, value);
            }),
        );
    }
    speed_row = speed_row
        .child(
            button(format!("vol-down-{i}"), "−", 28.0, pal.button, pal.button_text)
                .on_press(move |s: &mut AppState| s.adjust_volume(i, -5.0)),
        )
        .child(
            text(format!(
                "音量 {:.0}",
                p.snapshot.volume.unwrap_or(80.0)
            ))
            .font(type_::LABEL)
            .color(t.text),
        )
        .child(
            button(format!("vol-up-{i}"), "+", 28.0, pal.button, pal.button_text)
                .on_press(move |s: &mut AppState| s.adjust_volume(i, 5.0)),
        )
        .child(
            button(
                format!("mute-{i}"),
                if p.snapshot.mute == Some(true) { "取消静音" } else { "静音" },
                74.0,
                if p.snapshot.mute == Some(true) { pal.red } else { pal.button },
                pal.button_text,
            )
            .on_press(move |s: &mut AppState| s.toggle_mute(i)),
        );

    // Row D: pitch-correction option badge and overlay hint (the dropdown trigger lives in the
    // title row; its Rune-drawn panel drops down from there over the top of the video area).
    let overlay_row = row()
        .w_full()
        .h(28.0)
        .gap(10.0)
        .items_center()
        .child(
            text(format!(
                "audio-pitch-correction={}",
                p.snapshot
                    .audio_pitch_correction
                    .clone()
                    .unwrap_or_else(|| "(mpv 未创建)".into())
            ))
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
        .child(
            text("标题栏「Rune 下拉框」向下覆盖视频；「原生菜单」为 Win32 菜单")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );

    let status = col()
        .w_full()
        .gap(2.0)
        .child(
            text(status_summary(s, i))
                .font(type_::LABEL)
                .color(if p.mpv.is_some() { pal.green } else { t.text })
                .wrap(),
        )
        .child(
            text(if let Some(err) = &p.last_error {
                format!("错误: {err}")
            } else if !p.ui_note.is_empty() {
                p.ui_note.clone()
            } else {
                "选中视频不创建 mpv；点击播放才 loadfile；暂停不释放；停止卸载文件".into()
            })
            .font(type_::LABEL)
            .color(if p.last_error.is_some() { pal.red } else { t.text_secondary })
            .wrap(),
        );

    col()
        .key(format!("panel-{i}"))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .padding(10.0)
        .gap(8.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(10.0)
        .child(title_row)
        .child(video)
        .child(select_row)
        .child(transport)
        .child(speed_row)
        .child(overlay_row)
        .child(status)
}

fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let _ = cx.system_dark();
    let dark = true;
    let pal = palette();
    let t = pal.t;

    let header = row()
        .w_full()
        .h(46.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text("FrameShelf · libmpv × Rune El::native_view Spike")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            text("应用自建子 HWND 承载 libmpv（vo=gpu-next/d3d11）· 控制条全部位于视频矩形之外")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(header)
        .child(
            row()
                .key("panels")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(10.0)
                .gap(10.0)
                .child(panel_el(s, 0, &pal, dark))
                .child(panel_el(s, 1, &pal, dark)),
        );

    // Rune-drawn in-window dropdown overlays, attached at the root so they are not clipped by
    // the panel. They anchor below the title-row menu button (Side::Bottom) and overlap the top
    // of the video rectangle, exercising Rune's occluder/SetWindowRgn handling over the mpv HWND.
    for i in 0..PLAYER_COUNT {
        if s.panels[i].menu_open && !s.panels[i].destroyed {
            let mut overlay = col()
                .key(format!("dropdown-{i}"))
                .anchored(format!("menu-button-{i}"), Side::Bottom, Align::Start, 6.0)
                .w(250.0)
                .padding(8.0)
                .gap(4.0)
                .fill(pal.overlay)
                .border(2.0, oklch(0.98, 0.0, 0.0))
                .radius(8.0)
                .child(
                    text("Rune 窗口内下拉框（覆盖在视频上）")
                        .font(type_::TITLE)
                        .color(pal.overlay_text),
                );
            for choice in ["选项 A（覆盖视频）", "选项 B（覆盖视频）", "选项 C（覆盖视频）"] {
                overlay = overlay.child(
                    row()
                        .key(format!("dropdown-{i}-{choice}"))
                        .role("button")
                        .label(choice.to_string())
                        .w_full()
                        .h(26.0)
                        .px(8.0)
                        .items_center()
                        .fill(oklch(0.86, 0.09, 330.0))
                        .radius(4.0)
                        .child(text(choice).font(type_::LABEL).color(pal.overlay_text))
                        .on_press(move |s: &mut AppState| s.close_menu_with(i, choice)),
                );
            }
            root = root.child(overlay);
        }
    }

    root
}

// ---------------------------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------------------------

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("mpv-native-view: {err}");
            std::process::exit(2);
        }
    };

    let api = match MpvApi::load(&cfg.dll) {
        Ok(api) => Rc::new(api),
        Err(err) => {
            eprintln!("mpv-native-view: {err}");
            if let Some(report) = &cfg.report {
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(report) {
                    let _ = writeln!(
                        f,
                        "{{\"type\":\"event\",\"event\":\"startup_failed\",\"error\":{}}}",
                        jstr(&err)
                    );
                }
            }
            std::process::exit(2);
        }
    };

    let state = AppState::new(api, &cfg);
    let spec = AppSpec::<AppState> {
        poll: Some(poll),
        ..AppSpec::new(
            "FrameShelf · libmpv native_view Spike",
            (1280.0, 840.0),
            || panic!("state is supplied via with_state"),
            view,
        )
    };
    App::new(spec).with_state(state).run();
}
