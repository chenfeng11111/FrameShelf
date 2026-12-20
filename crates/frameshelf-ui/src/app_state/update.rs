//! 应用内更新状态与交互（检查、下载、重启安装）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use crate::services::UpdateCheck;

use super::{AppState, DialogState, UiMessage};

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

pub struct UpdateUiState {
    pub auto_check_done: bool,
    pub auto_check_deadline: Option<f64>,
    pub checking: bool,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for UpdateUiState {
    fn default() -> Self {
        Self {
            auto_check_done: false,
            auto_check_deadline: None,
            checking: false,
            cancel: None,
        }
    }
}

fn send_apply(
    tx: &std::sync::mpsc::Sender<UiMessage>,
    action: impl FnOnce(&mut AppState) + Send + 'static,
) {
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
        self.dialog = Some(DialogState::Update(UpdateDialogState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total: info.size,
        }));
        let tx = self.make_poster();
        let version = info.version.clone();
        let expected_size = info.size;
        let info_for_result = info.clone();
        self.spawn_task("frameshelf-download-update", move || {
            let started = Instant::now();
            let last_emit = AtomicU64::new(0);
            let observer = tx.clone();
            let progress = move |downloaded: u64, total: u64| {
                let elapsed = started.elapsed().as_millis() as u64;
                let previous = last_emit.load(Ordering::Relaxed);
                let done = total > 0 && downloaded >= total;
                if !done && elapsed.saturating_sub(previous) < 100 {
                    return;
                }
                last_emit.store(elapsed, Ordering::Relaxed);
                let total = if total > 0 { total } else { expected_size };
                send_apply(&observer, move |state| {
                    if let Some(DialogState::Update(UpdateDialogState::Downloading {
                        downloaded: current,
                        total: current_total,
                        ..
                    })) = state.dialog.as_mut()
                    {
                        *current = downloaded;
                        *current_total = total.max(expected_size);
                    }
                });
            };
            let result = backend.download_and_stage(&version, &progress, &cancel);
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
        let Some(backend) = self.app_services.update_backend.clone() else {
            return;
        };
        let info = match &self.dialog {
            Some(DialogState::Update(UpdateDialogState::Ready { info })) => info.clone(),
            _ => return,
        };
        self.dialog = Some(DialogState::Update(UpdateDialogState::Installing {
            info: info.clone(),
        }));
        match backend.launch_apply(&info.version) {
            Ok(()) => {
                self.save_layout_snapshot();
                self.settings.items_per_row = self.browse.items_per_row as i32;
                if let Some(store) = &self.app_services.settings_store {
                    let _ = store.save(&self.settings);
                }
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
