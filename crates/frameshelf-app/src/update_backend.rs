//! 把 `frameshelf-update` 适配为 UI 层的 `UpdateBackend`。

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use frameshelf_ui::services::{UpdateBackend, UpdateCheck, UpdatePhase, UpdateProgress};

pub struct AppUpdateBackend {
    config: frameshelf_update::UpdateConfig,
    pending_info: Mutex<Option<frameshelf_update::UpdateInfo>>,
    staged: Mutex<Option<frameshelf_update::StagedUpdate>>,
    restart_args: Vec<String>,
}

impl AppUpdateBackend {
    pub fn new(config: frameshelf_update::UpdateConfig, restart_args: Vec<String>) -> Self {
        Self {
            config,
            pending_info: Mutex::new(None),
            staged: Mutex::new(None),
            restart_args,
        }
    }

    fn pending_update(&self, version: &str) -> Result<frameshelf_update::UpdateInfo, String> {
        self.pending_info
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .filter(|info| info.version.to_string() == version)
            .ok_or_else(|| "没有待下载的更新信息，请重新检查更新".to_string())
    }
}

impl UpdateBackend for AppUpdateBackend {
    fn current_version(&self) -> String {
        frameshelf_update::current_version_text()
    }

    fn check(&self) -> Result<UpdateCheck, String> {
        let current = frameshelf_update::current_version();
        match frameshelf_update::check_for_update(&self.config, current)? {
            frameshelf_update::CheckOutcome::UpToDate { latest } => Ok(UpdateCheck::UpToDate {
                latest: latest.to_string(),
            }),
            frameshelf_update::CheckOutcome::Available(info) => {
                let check = UpdateCheck::Available {
                    version: info.version.to_string(),
                    notes: info.notes.clone(),
                    pub_date: info.pub_date.clone(),
                    size: info.size,
                };
                if let Ok(mut guard) = self.pending_info.lock() {
                    *guard = Some(info);
                }
                Ok(check)
            }
        }
    }

    fn download_and_stage(
        &self,
        version: &str,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let info = self.pending_update(version)?;
        let work_root = frameshelf_update::apply::updates_root();
        let staged = frameshelf_update::download_and_stage(&info, &work_root, progress, cancel)?;
        if let Ok(mut guard) = self.staged.lock() {
            *guard = Some(staged);
        }
        Ok(())
    }

    fn download_and_stage_detailed(
        &self,
        version: &str,
        progress: &(dyn Fn(UpdateProgress) + Send + Sync),
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let info = self.pending_update(version)?;
        let work_root = frameshelf_update::apply::updates_root();
        let forward = |update: frameshelf_update::UpdateProgress| {
            progress(UpdateProgress {
                phase: match update.phase {
                    frameshelf_update::UpdatePhase::Preparing => UpdatePhase::Preparing,
                    frameshelf_update::UpdatePhase::Downloading => UpdatePhase::Downloading,
                    frameshelf_update::UpdatePhase::Verifying => UpdatePhase::Verifying,
                    frameshelf_update::UpdatePhase::Staging => UpdatePhase::Staging,
                },
                downloaded: update.downloaded,
                total: update.total,
                incremental: update.incremental,
                files_done: update.files_done,
                files_total: update.files_total,
                current_file: update.current_file,
                reused_files: update.reused_files,
                changed_files: update.changed_files,
            });
        };
        let staged = frameshelf_update::download_and_stage_with_progress(
            &info, &work_root, &forward, cancel,
        )?;
        if let Ok(mut guard) = self.staged.lock() {
            *guard = Some(staged);
        }
        Ok(())
    }

    fn launch_apply(&self, version: &str) -> Result<(), String> {
        let staged = self
            .staged
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .filter(|staged| staged.version.to_string() == version)
            .ok_or_else(|| "更新尚未准备完成，请重新下载".to_string())?;
        frameshelf_update::launch_apply_helper(&staged, &self.restart_args)?;
        if let Ok(mut guard) = self.staged.lock() {
            *guard = None;
        }
        Ok(())
    }
}
