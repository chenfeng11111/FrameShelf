//! 应用内更新状态与交互（检查、下载、重启安装）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::services::{UpdateCheck, UpdatePhase, UpdateProgress};

use super::{AppState, DialogState, UiMessage, UiPoster};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfoState {
    pub version: String,
    pub notes: String,
    pub pub_date: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDialogState {
    Checking,
    UpToDate {
        latest: String,
    },
    Available {
        info: UpdateInfoState,
    },
    Downloading {
        info: UpdateInfoState,
        downloaded: u64,
        total: u64,
    },
    Ready {
        info: UpdateInfoState,
    },
    Installing {
        info: UpdateInfoState,
    },
    Error {
        info: Option<UpdateInfoState>,
        message: String,
    },
}

impl UpdateDialogState {
    pub fn allows_close(&self) -> bool {
        matches!(
            self,
            Self::UpToDate { .. }
                | Self::Available { .. }
                | Self::Error { .. }
                | Self::Ready { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateDownloadDetail {
    pub phase: UpdatePhase,
    pub incremental: bool,
    pub files_done: usize,
    pub files_total: usize,
    pub current_file: Option<String>,
    pub reused_files: usize,
    pub changed_files: usize,
    pub speed_bps: u64,
}

impl Default for UpdateDownloadDetail {
    fn default() -> Self {
        Self {
            phase: UpdatePhase::Preparing,
            incremental: false,
            files_done: 0,
            files_total: 0,
            current_file: None,
            reused_files: 0,
            changed_files: 0,
            speed_bps: 0,
        }
    }
}

pub struct UpdateUiState {
    pub auto_check_done: bool,
    pub auto_check_deadline: Option<f64>,
    pub checking: bool,
    pub cancel: Option<Arc<AtomicBool>>,
    pub download_detail: UpdateDownloadDetail,
}

impl Default for UpdateUiState {
    fn default() -> Self {
        Self {
            auto_check_done: false,
            auto_check_deadline: None,
            checking: false,
            cancel: None,
            download_detail: UpdateDownloadDetail::default(),
        }
    }
}

struct ProgressTracker {
    phase: Option<UpdatePhase>,
    emitted_phase: Option<UpdatePhase>,
    last_sample: Instant,
    last_bytes: u64,
    speed_bps: f64,
    last_emit: Instant,
}

impl ProgressTracker {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            phase: None,
            emitted_phase: None,
            last_sample: now,
            last_bytes: 0,
            speed_bps: 0.0,
            last_emit: now,
        }
    }
}

fn send_apply(tx: &UiPoster, action: impl FnOnce(&mut AppState) + Send + 'static) {
    let _ = tx.send(UiMessage::Apply(Box::new(action)));
}

impl AppState {
    /// Check for a newer version. `manual` shows dialog feedback for up-to-date/errors.
    pub fn check_for_update(&mut self, manual: bool) {
        let Some(backend) = self.app_services.update_backend.clone() else {
            if manual {
                self.show_error("检查更新", "当前构建不支持应用内更新。");
            }
            return;
        };
        if self.update.checking {
            return;
        }
        self.update.checking = true;
        if manual {
            self.message = None;
            self.dialog = Some(DialogState::Update(UpdateDialogState::Checking));
        }
        self.spawn_post("frameshelf-check-update", move |tx| {
            let result = backend.check();
            send_apply(&tx, move |state| {
                state.update.checking = false;
                state.apply_update_check_result(result, manual);
            });
        });
    }

    fn apply_update_check_result(&mut self, result: Result<UpdateCheck, String>, manual: bool) {
        match result {
            Ok(UpdateCheck::UpToDate { latest }) => {
                if manual
                    || matches!(
                        self.dialog,
                        Some(DialogState::Update(UpdateDialogState::Checking))
                    )
                {
                    self.dialog = Some(DialogState::Update(UpdateDialogState::UpToDate { latest }));
                }
            }
            Ok(UpdateCheck::Available {
                version,
                notes,
                pub_date,
                size,
            }) => {
                if !manual && self.settings.skipped_version.as_deref() == Some(version.as_str()) {
                    return;
                }
                let info = UpdateInfoState {
                    version,
                    notes,
                    pub_date,
                    size,
                };
                if manual
                    || self.dialog.is_none()
                    || matches!(self.dialog, Some(DialogState::Update(_)))
                {
                    self.dialog = Some(DialogState::Update(UpdateDialogState::Available { info }));
                }
            }
            Err(error) => {
                if manual {
                    self.dialog = Some(DialogState::Update(UpdateDialogState::Error {
                        info: None,
                        message: error,
                    }));
                }
            }
        }
    }

    /// Start downloading (and staging) the update shown in the dialog.
    pub fn start_update_download(&mut self) {
        let Some(backend) = self.app_services.update_backend.clone() else {
            return;
        };
        let info = match &self.dialog {
            Some(DialogState::Update(
                UpdateDialogState::Available { info }
                | UpdateDialogState::Error {
                    info: Some(info), ..
                },
            )) => info.clone(),
            _ => return,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.update.cancel = Some(Arc::clone(&cancel));
        self.update.download_detail = UpdateDownloadDetail::default();
        self.dialog = Some(DialogState::Update(UpdateDialogState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total: 0,
        }));
        let tx = self.make_poster();
        let version = info.version.clone();
        let expected_size = info.size;
        let info_for_result = info.clone();
        self.spawn_task("frameshelf-download-update", move || {
            let tracker = std::sync::Mutex::new(ProgressTracker::new());
            let observer = tx.clone();
            let progress = move |update: UpdateProgress| {
                let now = Instant::now();
                let mut tracker = tracker
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if tracker.phase != Some(update.phase) {
                    tracker.phase = Some(update.phase);
                    tracker.last_sample = now;
                    tracker.last_bytes = update.downloaded;
                    if update.phase != UpdatePhase::Downloading {
                        tracker.speed_bps = 0.0;
                    }
                }
                if update.phase == UpdatePhase::Downloading {
                    let elapsed = now.duration_since(tracker.last_sample).as_secs_f64();
                    if elapsed >= 0.15 {
                        let delta = update.downloaded.saturating_sub(tracker.last_bytes) as f64;
                        let instant = delta / elapsed;
                        if instant > 0.0 {
                            if tracker.speed_bps <= 0.0 {
                                tracker.speed_bps = instant;
                            } else {
                                tracker.speed_bps = tracker.speed_bps * 0.65 + instant * 0.35;
                            }
                        } else {
                            tracker.speed_bps *= 0.8;
                        }
                        tracker.last_sample = now;
                        tracker.last_bytes = update.downloaded;
                    }
                }
                let done = update.total > 0 && update.downloaded >= update.total;
                let phase_changed = tracker.emitted_phase != Some(update.phase);
                let throttle_elapsed = now.duration_since(tracker.last_emit).as_secs_f64();
                if !done && !phase_changed && throttle_elapsed < 0.1 {
                    return;
                }
                tracker.last_emit = now;
                tracker.emitted_phase = Some(update.phase);
                let speed_bps = tracker.speed_bps.round() as u64;
                let downloaded = update.downloaded;
                let total = if update.total > 0 {
                    update.total
                } else if update.phase == UpdatePhase::Downloading {
                    expected_size
                } else {
                    0
                };
                let detail = UpdateDownloadDetail {
                    phase: update.phase,
                    incremental: update.incremental,
                    files_done: update.files_done,
                    files_total: update.files_total,
                    current_file: update.current_file,
                    reused_files: update.reused_files,
                    changed_files: update.changed_files,
                    speed_bps,
                };
                drop(tracker);
                send_apply(&observer, move |state| {
                    if let Some(DialogState::Update(UpdateDialogState::Downloading {
                        downloaded: current,
                        total: current_total,
                        ..
                    })) = state.dialog.as_mut()
                    {
                        *current = downloaded;
                        *current_total = total;
                        state.update.download_detail = detail;
                    }
                });
            };
            let result = backend.download_and_stage_detailed(&version, &progress, &cancel);
            send_apply(&tx, move |state| {
                state.update.cancel = None;
                state.apply_update_download_result(result, info_for_result);
            });
        });
    }

    fn apply_update_download_result(&mut self, result: Result<(), String>, info: UpdateInfoState) {
        match result {
            Ok(()) => {
                self.dialog = Some(DialogState::Update(UpdateDialogState::Ready { info }));
            }
            Err(error) if error == "已取消" => {
                self.dialog = Some(DialogState::Update(UpdateDialogState::Available { info }));
            }
            Err(error) => {
                self.dialog = Some(DialogState::Update(UpdateDialogState::Error {
                    info: Some(info),
                    message: error,
                }));
            }
        }
    }

    pub fn cancel_update_download(&mut self) {
        if let Some(cancel) = &self.update.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn skip_update_version(&mut self) {
        let version = match &self.dialog {
            Some(DialogState::Update(UpdateDialogState::Available { info })) => {
                Some(info.version.clone())
            }
            _ => None,
        };
        if let Some(version) = version {
            self.settings.skipped_version = Some(version);
            self.persist_settings();
            self.dialog = None;
        }
    }

    pub fn close_update_dialog(&mut self) {
        if self
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.allows_close())
        {
            self.dialog = None;
        }
    }

    /// Launch the updater helper and exit so it can replace the install directory.
    pub fn install_update_now(&mut self) {
        let info = match &self.dialog {
            Some(DialogState::Update(UpdateDialogState::Ready { info })) => info.clone(),
            _ => return,
        };
        // 进程立即退出会打断进行中的文件操作（移动/重命名/删除/导入），留下
        // “文件已移动、记录未更新”的资源库；因此必须等它们全部结束。
        if self.file_ops_active() > 0 {
            self.show_error(
                "无法安装更新",
                "有文件操作正在进行（移动、重命名、删除或导入）。请等待它们完成后再安装更新。",
            );
            return;
        }
        let Some(backend) = self.app_services.update_backend.clone() else {
            return;
        };
        self.dialog = Some(DialogState::Update(UpdateDialogState::Installing {
            info: info.clone(),
        }));
        match backend.launch_apply(&info.version) {
            Ok(()) => {
                self.save_layout_snapshot();
                self.settings.items_per_row = self.browse.items_per_row as i32;
                // 进程即将退出：把最终快照交给串行保存队列并等它落盘，
                // 不再与尚未完成的异步保存并发。
                self.persist_settings();
                self.flush_settings();
                // The helper waits for this process to exit before swapping files.
                std::process::exit(0);
            }
            Err(error) => {
                self.dialog = Some(DialogState::Update(UpdateDialogState::Error {
                    info: Some(info),
                    message: error,
                }));
            }
        }
    }
}
