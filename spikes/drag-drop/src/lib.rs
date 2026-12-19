//! Spike 5: Explorer drag-and-drop import, drop timing and native shell integration on Rune.
//!
//! Public pieces:
//! - [`drop_rules`] — faithful port of legacy `BrowseDropRules` / `MediaFormats` filter rules.
//! - [`import_tree`] — dropped files as single entries, dropped folders with sub-directory tree.
//! - [`activation`] — deferred main-window foreground activation (Rune API first, Win32 fallback).
//! - [`AppState`] / [`view`] / [`poll_app`] — the runnable Rune demo.

pub mod activation;
pub mod drop_rules;
pub mod import_tree;
pub mod log;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::tok::{self, radius, type_};
use rune::{
    Color, Cursor, Cx, DragOperation, El, FileDialogOptions, FileDialogResult, ScrollSpec, Tx,
    WakeKey, col, el, row, text,
};

use crate::activation::{ActivationMode, ActivationReport};
use crate::drop_rules::{MediaKind, accepted_paths, media_kind, rejected_paths};
use crate::import_tree::{EntryKind, ImportEntry, scan_import};

pub const WINDOW_TITLE: &str = "FrameShelf Drag-Drop Spike";
pub const WINDOW_SIZE: (f32, f32) = (1160.0, 780.0);

/// Keyed wake used to defer the post-drop work to a later message-loop turn.
pub const IMPORT_WAKE_KEY: WakeKey = WakeKey::new(0xD20D_0001);
/// Delay before the deferred turn may run. The frame that ran the drop callback also runs a
/// same-frame follow-up `poll` at the same clock; `due_at = clock + 1 ms` makes that follow-up
/// skip and lets the next message-loop frame (scheduled by this wake) perform the activation.
pub const DEFER_DELAY: Duration = Duration::from_millis(1);

#[derive(Clone, Debug, PartialEq)]
pub struct DropCallbackTrace {
    pub seq: u64,
    pub received: usize,
    pub accepted: Vec<PathBuf>,
    pub rejected: usize,
    pub clock_s: f64,
    /// Wall-clock time spent inside the `on_drop_files` callback body (logging excluded).
    pub body_micros: u128,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingDrop {
    pub seq: u64,
    pub accepted: Vec<PathBuf>,
    pub rejected: usize,
    pub armed_at: f64,
    pub due_at: f64,
}

#[derive(Clone, Debug)]
pub struct AppState {
    /// Legacy `HasLibrary`: when false every drag is refused by `accepts_drag`.
    pub library_ready: bool,
    pub drop_over: bool,
    pub rejected_over: bool,
    pub hover_paths: Vec<PathBuf>,
    pub drop_trace: Vec<DropCallbackTrace>,
    pub pending_drop: Option<PendingDrop>,
    pub next_seq: u64,
    pub deferred_runs: u32,
    pub import_open: bool,
    pub import_entries: Vec<ImportEntry>,
    pub import_notes: Vec<String>,
    pub import_roots: Vec<PathBuf>,
    pub import_summary: String,
    pub imported_roots: Vec<PathBuf>,
    pub imported_entries: usize,
    pub last_activation: Option<ActivationReport>,
    pub last_status: String,
    pub dialog_note: Option<String>,
    pub activation_mode: ActivationMode,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            library_ready: true,
            drop_over: false,
            rejected_over: false,
            hover_paths: Vec::new(),
            drop_trace: Vec::new(),
            pending_drop: None,
            next_seq: 0,
            deferred_runs: 0,
            import_open: false,
            import_entries: Vec::new(),
            import_notes: Vec::new(),
            import_roots: Vec::new(),
            import_summary: String::new(),
            imported_roots: Vec::new(),
            imported_entries: 0,
            last_activation: None,
            last_status: "把资源管理器中的媒体文件或文件夹拖到右侧投放区域".into(),
            dialog_note: None,
            activation_mode: ActivationMode::from_env(),
        }
    }
}

impl AppState {
    /// Body of the `El::on_drop_files` callback. It only filters and books the work for the next
    /// turn: no directory scan, no window activation and no blocking call happens here, so the
    /// callback returns in microseconds and lets the drag source finish `DoDragDrop`.
    pub fn handle_drop_files(&mut self, files: &[PathBuf], tx: &mut Tx) {
        let started = Instant::now();
        let accepted = accepted_paths(files);
        let rejected = rejected_paths(files);
        let clock = tx.clock();
        let seq = self.next_seq;
        self.next_seq += 1;

        self.drop_over = false;
        self.hover_paths.clear();

        if !self.library_ready || accepted.is_empty() {
            let micros = started.elapsed().as_micros();
            self.drop_trace.push(DropCallbackTrace {
                seq,
                received: files.len(),
                accepted: Vec::new(),
                rejected: rejected.len(),
                clock_s: clock,
                body_micros: micros,
            });
            self.last_status = if !self.library_ready {
                format!(
                    "已拒绝投放：资源库不可用（HasLibrary=false），{} 个路径被过滤",
                    rejected.len()
                )
            } else {
                format!(
                    "已拒绝投放：没有可导入的路径（{} 个被过滤）",
                    rejected.len()
                )
            };
            log::log_line(format!(
                "drop_callback seq={seq} result=rejected library_ready={} received={} rejected={} clock={clock:.3} body_us={micros}",
                self.library_ready,
                files.len(),
                rejected.len()
            ));
            return;
        }

        let due_at = clock + DEFER_DELAY.as_secs_f64();
        self.pending_drop = Some(PendingDrop {
            seq,
            accepted: accepted.clone(),
            rejected: rejected.len(),
            armed_at: clock,
            due_at,
        });
        self.last_status = format!(
            "Drop 回调已返回（{} 个路径接收，{} 个过滤），等待下一轮消息循环提窗并打开导入窗口…",
            accepted.len(),
            rejected.len()
        );
        // Schedule the next frame; this callback itself does not touch any window.
        tx.wake_after_key(IMPORT_WAKE_KEY, DEFER_DELAY);

        let micros = started.elapsed().as_micros();
        self.drop_trace.push(DropCallbackTrace {
            seq,
            received: files.len(),
            accepted: accepted.clone(),
            rejected: rejected.len(),
            clock_s: clock,
            body_micros: micros,
        });
        let names: Vec<String> = accepted
            .iter()
            .map(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_string_lossy().into_owned())
            })
            .collect();
        log::log_line(format!(
            "drop_callback seq={seq} result=queued received={} accepted={} rejected={} clock={clock:.3} due_at={due_at:.3} body_us={micros} accepted_names={names:?}",
            files.len(),
            accepted.len(),
            rejected.len()
        ));
    }

    pub fn default_action_path(&self) -> Option<PathBuf> {
        self.import_entries
            .iter()
            .find(|e| matches!(e.kind, EntryKind::Image | EntryKind::Video))
            .map(|e| e.source.clone())
    }

    /// Test/probe hook: makes `path` the target of the "open with default program" and
    /// "reveal in Explorer" buttons without going through a drag (used by
    /// `scripts/run-real-integrations.ps1` via `FS_SPIKE_PROBE`).
    pub fn push_probe_action_path(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kind = match media_kind(&path) {
            Some(MediaKind::Video) => EntryKind::Video,
            _ => EntryKind::Image,
        };
        self.import_entries.retain(|e| e.source != path);
        self.import_entries.push(ImportEntry {
            relative: PathBuf::from(&name),
            name,
            depth: 0,
            kind,
            source: path,
        });
    }

    pub fn accept_dialog_pick(&mut self, path: PathBuf, via: &str) {
        log::log_line(format!("dialog.{via}.picked path={}", path.display()));
        let scan = scan_import(std::slice::from_ref(&path));
        let added = scan.entries.len();
        self.import_roots.clear();
        self.import_roots.push(path.clone());
        self.import_entries = scan.entries;
        self.import_notes = scan.notes;
        self.import_open = true;
        self.import_summary = format!(
            "导入窗口：{} 个根路径，共 {} 项（含子目录结构）",
            self.import_roots.len(),
            self.import_entries.len()
        );
        self.dialog_note = Some(format!("{via} 选择了 {}，新增 {added} 项", path.display()));
        self.last_status = self.dialog_note.clone().unwrap_or_default();
    }

    pub fn apply_dialog_result(&mut self, via: &str, result: FileDialogResult, tx: &mut Tx) {
        match result {
            Ok(Some(path)) => self.accept_dialog_pick(path, via),
            Ok(None) => {
                log::log_line(format!("dialog.{via}.cancelled"));
                self.dialog_note = Some(format!("{via} 已取消"));
                self.last_status = format!("{via} 已取消（回调在后续帧触发，事件循环未被阻塞）");
            }
            Err(err) => {
                log::log_line(format!("dialog.{via}.error {err}"));
                self.dialog_note = Some(format!("{via} 失败: {err}"));
                self.last_status = format!("{via} 失败: {err}");
            }
        }
        let _ = tx;
    }

    pub fn confirm_import(&mut self) {
        let roots = self.import_roots.len();
        let entries = self.import_entries.len();
        self.imported_roots.extend(self.import_roots.clone());
        self.imported_entries += entries;
        self.import_open = false;
        self.last_status = format!("已确认导入：{entries} 项（{roots} 个根路径）加入导入列表");
        log::log_line(format!(
            "import_window.confirm entries={entries} roots={roots} total_entries={}",
            self.imported_entries
        ));
    }

    pub fn cancel_import(&mut self) {
        log::log_line(format!(
            "import_window.cancel entries={} roots={}",
            self.import_entries.len(),
            self.import_roots.len()
        ));
        self.import_open = false;
        self.last_status = "已取消导入窗口".into();
    }

    pub fn open_default_program(&mut self, tx: &mut Tx) {
        let Some(path) = self.default_action_path() else {
            self.last_status = "没有可打开的文件：请先拖入媒体文件或文件夹".into();
            return;
        };
        match tx.open_path(&path) {
            Ok(()) => {
                self.last_status = format!("已请求默认程序打开: {}", path.display());
                log::log_line(format!("path.open_path.queued path={}", path.display()));
            }
            Err(err) => {
                self.last_status = format!("默认程序打开失败: {err}");
                log::log_line(format!(
                    "path.open_path.error path={} err={err}",
                    path.display()
                ));
            }
        }
    }

    pub fn reveal_in_explorer(&mut self, tx: &mut Tx) {
        let Some(path) = self.default_action_path() else {
            self.last_status = "没有可定位的文件：请先拖入媒体文件或文件夹".into();
            return;
        };
        match tx.reveal_path(&path) {
            Ok(()) => {
                self.last_status = format!("已请求在资源管理器中定位: {}", path.display());
                log::log_line(format!("path.reveal_path.queued path={}", path.display()));
            }
            Err(err) => {
                self.last_status = format!("资源管理器定位失败: {err}");
                log::log_line(format!(
                    "path.reveal_path.error path={} err={err}",
                    path.display()
                ));
            }
        }
    }

    pub fn request_open_file(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "选择媒体文件（FrameShelf Spike）".into(),
            ..Default::default()
        }
        .filter(
            "媒体文件",
            &[
                "jpg", "jpeg", "png", "gif", "webp", "bmp", "mp4", "mkv", "mov", "webm",
            ],
        );
        log::log_line("dialog.open_file.request");
        tx.open_file(options, |s: &mut AppState, result, tx| {
            s.apply_dialog_result("打开文件", result, tx);
        });
    }

    pub fn request_open_folder(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "选择文件夹（FrameShelf Spike）".into(),
            ..Default::default()
        };
        log::log_line("dialog.open_folder.request");
        tx.open_folder(options, |s: &mut AppState, result, tx| {
            s.apply_dialog_result("打开文件夹", result, tx);
        });
    }

    fn scene_hover(&mut self) {
        self.drop_over = true;
        self.hover_paths = vec![
            PathBuf::from(r"C:\fixtures\still.png"),
            PathBuf::from(r"C:\fixtures\album"),
        ];
        self.last_status = "拖入高亮：松开后将在下一轮消息循环打开导入窗口".into();
    }

    fn scene_rejected(&mut self) {
        self.rejected_over = true;
        self.last_status = "拒绝高亮：拖入内容没有可导入的媒体文件或文件夹".into();
    }

    fn scene_import(&mut self) {
        self.import_open = true;
        self.import_roots = vec![
            PathBuf::from(r"C:\fixtures\still.png"),
            PathBuf::from(r"C:\fixtures\album"),
        ];
        self.import_entries = vec![
            ImportEntry {
                relative: PathBuf::from("still.png"),
                name: "still.png".into(),
                depth: 0,
                kind: EntryKind::Image,
                source: PathBuf::from(r"C:\fixtures\still.png"),
            },
            ImportEntry {
                relative: PathBuf::from("album"),
                name: "album".into(),
                depth: 0,
                kind: EntryKind::Folder,
                source: PathBuf::from(r"C:\fixtures\album"),
            },
            ImportEntry {
                relative: PathBuf::from(r"album\sub"),
                name: "sub".into(),
                depth: 1,
                kind: EntryKind::Folder,
                source: PathBuf::from(r"C:\fixtures\album\sub"),
            },
            ImportEntry {
                relative: PathBuf::from(r"album\sub\clip.mp4"),
                name: "clip.mp4".into(),
                depth: 2,
                kind: EntryKind::Video,
                source: PathBuf::from(r"C:\fixtures\album\sub\clip.mp4"),
            },
            ImportEntry {
                relative: PathBuf::from(r"album\cover.jpg"),
                name: "cover.jpg".into(),
                depth: 1,
                kind: EntryKind::Image,
                source: PathBuf::from(r"C:\fixtures\album\cover.jpg"),
            },
        ];
        self.import_summary = "导入窗口：2 个根路径，共 5 项（含子目录结构）".into();
        self.last_status = "导入窗口已打开（5 项）".into();
    }
}

/// `AppSpec::poll`: runs on every frame before input/route/view. When the deferred drop is due,
/// this is the "next message-loop turn": bring the main window to the front, scan the dropped
/// roots and open the import window.
pub fn poll_app(state: &mut AppState, now: f64, _tx: &mut Tx) -> bool {
    let Some(pending) = state.pending_drop.as_ref() else {
        return false;
    };
    if now + 1e-9 < pending.due_at {
        return false;
    }
    let pending = state.pending_drop.take().expect("checked above");
    state.deferred_runs += 1;
    log::log_line(format!(
        "deferred_turn.begin seq={} now={now:.3} due_at={:.3} armed_at={:.3}",
        pending.seq, pending.due_at, pending.armed_at
    ));

    // 1) Bring the main window to the top / foreground (Rune API first, Win32 fallback).
    let report = activation::bring_to_front(state.activation_mode);
    log::log_line(format!(
        "deferred_turn.activate seq={} mode={} had_handle={} rune={} win32={} hwnd={:?} minimized={:?} fg_before={:?} fg_after={:?} self_foreground={:?} set_fg_ret={:?} notes={:?}",
        pending.seq,
        report.mode,
        report.had_window_handle,
        report.rune_api_called,
        report.win32_api_called,
        report.hwnd,
        report.was_minimized,
        report.foreground_before,
        report.foreground_after,
        report.foreground_is_self,
        report.set_foreground_returned,
        report.notes
    ));
    state.last_activation = Some(report);

    // 2) Open the import window and fill its list (scan happens here, outside the drop callback).
    let scan_started = Instant::now();
    let scan = scan_import(&pending.accepted);
    let scan_ms = scan_started.elapsed().as_secs_f64() * 1000.0;
    let entries = scan.entries.len();
    let roots = pending.accepted.len();
    state.import_entries = scan.entries;
    state.import_notes = scan.notes;
    state.import_roots = pending.accepted;
    state.import_open = true;
    state.import_summary = format!("导入窗口：{roots} 个根路径，共 {entries} 项（含子目录结构）");
    state.last_status = format!("导入窗口已打开（{entries} 项，扫描 {scan_ms:.2} ms）");
    log::log_line(format!(
        "deferred_turn.import_window_opened seq={} roots={roots} entries={entries} rejected={} scan_ms={scan_ms:.2}",
        pending.seq, pending.rejected
    ));
    for entry in state.import_entries.iter().take(60) {
        log::log_line(format!(
            "import_entry depth={} kind={} rel={}",
            entry.depth,
            entry.kind.label(),
            entry.relative_display()
        ));
    }
    true
}

// ---------------------------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------------------------

fn action_button(
    key: &'static str,
    label: &'static str,
    t: tok::Theme,
    handler: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .px(12.0)
        .py(7.0)
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.control_off)
        .hover(t.hover)
        .press(t.press)
        .child(text(label).font(type_::LABEL).color(t.text))
        .on_press(move |s: &mut AppState, tx: &mut Tx| handler(s, tx))
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let reject_red = Color {
        r: 0.92,
        g: 0.34,
        b: 0.34,
        a: 1.0,
    };

    let toolbar = row()
        .key("toolbar")
        .w_full()
        .h(60.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text("FrameShelf · 拖放与时序 Spike")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(el().grow(1.0))
        .child(action_button("open-file", "打开文件", t, |s, tx| {
            s.request_open_file(tx);
        }))
        .child(action_button(
            "open-folder",
            "打开文件夹",
            t,
            |s, tx| {
                s.request_open_folder(tx);
            },
        ))
        .child(action_button(
            "open-default",
            "默认程序打开",
            t,
            |s, tx| {
                s.open_default_program(tx);
            },
        ))
        .child(action_button(
            "reveal",
            "资源管理器定位",
            t,
            |s, tx| {
                s.reveal_in_explorer(tx);
            },
        ))
        .child(action_button(
            "toggle-library",
            if s.library_ready {
                "资源库: 可用"
            } else {
                "资源库: 不可用"
            },
            t,
            |s, _| {
                s.library_ready = !s.library_ready;
                s.last_status = if s.library_ready {
                    "资源库已启用（HasLibrary=true，可接收投放）".into()
                } else {
                    "资源库已禁用（HasLibrary=false，accepts_drag 将拒绝所有投放）".into()
                };
            },
        ));

    let activation_text = s
        .last_activation
        .as_ref()
        .map(|r| format!("时序验证: {}", r.summary()))
        .unwrap_or_else(|| "时序验证: 尚未发生 Drop".into());
    let trace_text = s
        .drop_trace
        .last()
        .map(|tr| {
            format!(
                "最近 Drop 回调: seq={} 接收={} 过滤={} 回调耗时={} µs（clock={:.3}s），延迟轮次={}",
                tr.seq,
                tr.accepted.len(),
                tr.rejected,
                tr.body_micros,
                tr.clock_s,
                s.deferred_runs
            )
        })
        .unwrap_or_else(|| "最近 Drop 回调: 无".into());
    let imported_text = if s.imported_entries == 0 {
        "已确认导入: 0 项".into()
    } else {
        format!(
            "已确认导入: {} 项（{} 个根路径）",
            s.imported_entries,
            s.imported_roots.len()
        )
    };

    let side = col()
        .key("side-panel")
        .w(380.0)
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .padding(14.0)
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text("过滤规则（BrowseDropRules 语义）")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            text("• 空白路径丢弃；路径去首尾空白\n• 不区分大小写去重，保留首次出现顺序\n• 文件夹（存在即接受，之后递归扫描）\n• 文件仅接受支持的图片/视频扩展名\n• 不存在或不支持的路径静默过滤\n• 资源库不可用时 accepts_drag 整次拒绝")
                .font(type_::BODY)
                .color(t.text_secondary)
                .wrap(),
        )
        .child(
            text("实测状态")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            text(s.last_status.clone())
                .key("status-text")
                .role("status")
                .label(s.last_status.clone())
                .font(type_::BODY)
                .color(t.text)
                .wrap(),
        )
        .child(
            text(trace_text)
                .key("trace-text")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .wrap(),
        )
        .child(
            text(activation_text)
                .key("activation-text")
                .font(type_::LABEL)
                .color(if s
                    .last_activation
                    .as_ref()
                    .and_then(|r| r.foreground_is_self)
                    .unwrap_or(false)
                {
                    accent
                } else {
                    t.text_secondary
                })
                .wrap(),
        )
        .child(
            text(imported_text)
                .key("imported-text")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(
            text(s.dialog_note.clone().unwrap_or_default())
                .key("dialog-note")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .wrap(),
        );

    let highlighted = s.drop_over && s.library_ready;
    let rejected = s.rejected_over;
    let zone_fill = if rejected {
        reject_red.alpha(0.12)
    } else if highlighted {
        accent.alpha(0.18)
    } else {
        t.card
    };
    let zone_border = if rejected {
        reject_red
    } else if highlighted {
        accent
    } else {
        t.control_off
    };

    let mut zone = col()
        .key("drop-zone")
        .role("region")
        .label("浏览区投放区域")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .center()
        .gap(10.0)
        .radius(radius::SM)
        .fill(zone_fill)
        .border(if highlighted || rejected { 2.0 } else { 1.0 }, zone_border);
    if !highlighted && !rejected {
        zone = zone
            .child(text("浏览区投放区域").font(type_::TITLE).color(t.text))
            .child(
                text("从资源管理器拖入媒体文件或文件夹")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            )
            .child(
                text("文件 → 单个条目；文件夹 → 递归保留子目录结构")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            );
    }
    zone = zone
        .on_drop_files(|s: &mut AppState, files, tx| s.handle_drop_files(files, tx))
        .accepts_drag(|s: &AppState, paths| {
            let ok = s.library_ready && !accepted_paths(paths).is_empty();
            log::log_line(format!(
                "accepts_drag library_ready={} paths={} -> {ok}",
                s.library_ready,
                paths.len()
            ));
            ok
        })
        .on_drop_hover(|s: &mut AppState, over, tx| {
            if s.drop_over != over {
                log::log_line(format!(
                    "drop_hover over={over} drag_paths={:?}",
                    tx.drag_paths().map(|p| p.len())
                ));
            }
            s.drop_over = over;
            if over {
                if let Some(paths) = tx.drag_paths() {
                    paths.clone_into(&mut s.hover_paths);
                }
            } else {
                s.hover_paths.clear();
            }
        })
        .on_drop_rejected(|s: &mut AppState, files, _| {
            s.rejected_over = false;
            let rejected = rejected_paths(files);
            s.last_status = format!(
                "已拒绝投放：{} 个路径中没有可导入的媒体文件或文件夹（{} 个被过滤）",
                files.len(),
                rejected.len()
            );
            log::log_line(format!(
                "drop_rejected received={} rejected={}",
                files.len(),
                rejected.len()
            ));
        })
        .on_drop_rejected_hover(|s: &mut AppState, over, _| {
            s.rejected_over = over;
        });

    if highlighted {
        let names: Vec<String> = s
            .hover_paths
            .iter()
            .take(6)
            .map(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_string_lossy().into_owned())
            })
            .collect();
        zone = zone.child(
            col()
                .key("drop-overlay")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .gap(6.0)
                .radius(radius::SM)
                .fill(accent.alpha(0.22))
                .border(2.0, accent)
                .child(text("松开以导入").font(type_::TITLE).color(t.text))
                .child(
                    text(format!(
                        "拖入 {} 个路径：{}",
                        s.hover_paths.len(),
                        names.join("、")
                    ))
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        );
    } else if rejected {
        zone = zone.child(
            col()
                .key("drop-rejected-overlay")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .gap(6.0)
                .radius(radius::SM)
                .fill(reject_red.alpha(0.16))
                .border(2.0, reject_red)
                .child(
                    text("不支持的投放内容")
                        .font(type_::TITLE)
                        .color(reject_red),
                )
                .child(
                    text("没有支持的图片/视频文件或文件夹")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let body = row()
        .key("body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .padding(12.0)
        .child(side)
        .child(zone);

    let footer_text = s
        .last_activation
        .as_ref()
        .map(|r| format!("{} · {}", s.last_status, r.summary()))
        .unwrap_or_else(|| s.last_status.clone());
    let footer = row()
        .key("status-bar")
        .w_full()
        .h(30.0)
        .px(16.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(text(footer_text).font(type_::LABEL).color(t.text_secondary));

    let mut root = col()
        .key("app-root")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(toolbar)
        .child(body)
        .child(footer);

    if s.import_open {
        let mut list = col()
            .key("import-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(2.0)
            .scroll(ScrollSpec::default());
        for (index, entry) in s.import_entries.iter().enumerate() {
            let row_fill = match entry.kind {
                EntryKind::Folder => t.card,
                EntryKind::Image | EntryKind::Video => t.bg,
            };
            list = list.child(
                row()
                    .key(format!("import-row-{index}"))
                    .w_full()
                    .px(8.0)
                    .py(4.0)
                    .gap(8.0)
                    .items_center()
                    .radius(radius::SM)
                    .fill(row_fill)
                    .child(text(entry.display_line()).font(type_::BODY).color(
                        if entry.kind == EntryKind::Folder {
                            t.text
                        } else {
                            t.text_secondary
                        },
                    ))
                    .child(el().grow(1.0))
                    .child(
                        text(entry.relative_display())
                            .font(type_::LABEL)
                            .color(t.text_secondary),
                    )
                    .child(text(entry.kind.label()).font(type_::LABEL).color(
                        if entry.kind == EntryKind::Folder {
                            accent
                        } else {
                            t.text_secondary
                        },
                    )),
            );
        }
        if !s.import_notes.is_empty() {
            list = list.child(
                col()
                    .key("import-notes")
                    .w_full()
                    .gap(2.0)
                    .padding(8.0)
                    .child(
                        text(s.import_notes.join("\n"))
                            .font(type_::LABEL)
                            .color(reject_red)
                            .wrap(),
                    ),
            );
        }

        let modal = col()
            .key("import-window")
            .role("dialog")
            .label("导入窗口")
            .w(760.0)
            .h(560.0)
            .padding(16.0)
            .gap(10.0)
            .radius(radius::SM)
            .fill(t.card)
            .border(1.0, t.control_off)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(text("导入窗口").font(type_::TITLE).color(t.text))
                    .child(el().grow(1.0))
                    .child(
                        text(format!(
                            "{} 个根路径 / {} 项",
                            s.import_roots.len(),
                            s.import_entries.len()
                        ))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                    ),
            )
            .child(
                text(s.import_summary.clone())
                    .key("import-summary")
                    .font(type_::BODY)
                    .color(t.text_secondary)
                    .wrap(),
            )
            .child(
                col()
                    .key("import-list-frame")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .padding(6.0)
                    .radius(radius::SM)
                    .fill(t.bg)
                    .border(1.0, t.control_off)
                    .child(list),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(
                        text("拖入的文件为单个条目；文件夹保留子目录结构（同旧版导入语义）")
                            .font(type_::LABEL)
                            .color(t.text_secondary),
                    )
                    .child(el().grow(1.0))
                    .child(action_button(
                        "import-confirm",
                        "确认导入",
                        t,
                        |s, _| {
                            s.confirm_import();
                        },
                    ))
                    .child(action_button("import-cancel", "取消", t, |s, _| {
                        s.cancel_import();
                    })),
            );

        let scrim = el()
            .key("import-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .fill(Color::BLACK.alpha(0.55))
            .modal(true, |s: &mut AppState| s.cancel_import())
            .child(modal);

        root = root.child(scrim);
    }

    root
}

/// A named scene mutator for `AppSpec::scenes` (headless `--scene` snapshots).
pub type SceneFn = fn(&mut AppState);

/// Scenes for headless snapshots: `--scene default|hover|rejected|import`.
pub const SCENES: &[(&str, SceneFn)] = &[
    ("default", |_| {}),
    ("hover", AppState::scene_hover),
    ("rejected", AppState::scene_rejected),
    ("import", AppState::scene_import),
];

/// Kept so tests can inspect how Rune maps a drag operation; the demo accepts Copy by default.
pub fn default_drop_operation() -> DragOperation {
    DragOperation::Copy
}
