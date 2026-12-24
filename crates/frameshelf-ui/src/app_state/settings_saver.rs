//! 串行化的设置保存队列。
//!
//! 设置变化会提交最新快照，中间版本直接覆盖；唯一的工作线程按顺序落盘，
//! 避免并发保存导致旧快照最后生效或 Windows 上同时改名失败。
//! 退出或安装更新前可以 [`SettingsSaver::flush`] 等待队列清空。

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use frameshelf_core::models::AppSettings;
use frameshelf_core::services::settings::AppSettingsService;

use super::{AppState, UiMessage, UiPoster};

#[derive(Default)]
struct State {
    /// 当前的设置存储；每次提交时更新（`AppState::app_services` 可以被整体替换）。
    store: Option<Arc<AppSettingsService>>,
    /// 尚未保存的最新快照及其版本号。
    latest: Option<(u64, AppSettings)>,
    submitted: u64,
    saved: u64,
    shutdown: bool,
    last_error: Option<String>,
    spawn_error: Option<String>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 只保留最新快照的串行设置保存器。
pub struct SettingsSaver {
    shared: Shared,
    worker: Option<JoinHandle<()>>,
}

impl SettingsSaver {
    /// 创建保存器并启动后台线程；没有设置存储时提交的内容直接视为已保存。
    pub fn new(poster: UiPoster) -> Self {
        let shared: Shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let thread_shared = Arc::clone(&shared);
        let worker = match thread::Builder::new()
            .name("frameshelf-save-settings".to_string())
            .spawn(move || worker_loop(thread_shared, poster))
        {
            Ok(worker) => Some(worker),
            Err(error) => {
                lock(&shared.0).spawn_error = Some(format!("无法启动设置保存线程：{error}"));
                None
            }
        };

        Self { shared, worker }
    }

    /// 提交最新快照；同一时刻只保留最新的一份，由后台线程按顺序落盘。
    pub fn submit(&self, store: Option<Arc<AppSettingsService>>, settings: AppSettings) {
        if self.worker.is_none() {
            return;
        }

        let (state, changed) = &*self.shared;
        let mut guard = lock(state);
        guard.store = store;
        guard.submitted += 1;
        guard.latest = Some((guard.submitted, settings));
        changed.notify_all();
    }

    /// 等到已提交的快照全部落盘；返回最近一次保存错误（如果有）。
    pub fn flush(&self) -> Option<String> {
        if self.worker.is_none() {
            return lock(&self.shared.0).spawn_error.clone();
        }

        let (state, changed) = &*self.shared;
        let mut guard = lock(state);
        while guard.saved < guard.submitted {
            guard = changed
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        guard.last_error.clone()
    }
}

impl Drop for SettingsSaver {
    fn drop(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };

        let (state, changed) = &*self.shared;
        lock(state).shutdown = true;
        changed.notify_all();
        // 线程退出前会先保存尚未落盘的最新快照。
        if worker.join().is_err() {
            eprintln!("FrameShelf: settings saver thread panicked");
        }
    }
}

fn worker_loop(shared: Shared, poster: UiPoster) {
    let (state, changed) = &*shared;

    loop {
        let pending = {
            let mut guard = lock(state);
            loop {
                if let Some(pending) = guard.latest.take() {
                    break Some((pending, guard.store.clone()));
                }
                if guard.shutdown {
                    break None;
                }
                guard = changed
                    .wait(guard)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };

        let Some(((version, settings), store)) = pending else {
            return;
        };

        let result = match store {
            Some(store) => store.save(&settings),
            None => Ok(()),
        };

        let error = {
            let mut guard = lock(state);
            guard.saved = version;
            guard.last_error = result.err().map(|error| error.to_string());
            changed.notify_all();
            guard.last_error.clone()
        };

        if let Some(error) = error
            && let Err(send_error) =
                poster.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                    s.set_status(format!("保存设置失败：{error}"));
                })))
        {
            eprintln!("FrameShelf: failed to report settings save error: {send_error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn poster() -> UiPoster {
        let (tx, _rx) = channel();
        UiPoster {
            tx,
            wake: Arc::new(Mutex::new(None)),
        }
    }

    #[test]
    fn only_the_latest_snapshot_is_saved_and_flush_waits_for_it() {
        let directory = std::env::temp_dir().join(format!(
            "frameshelf-settings-saver-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let store = Arc::new(AppSettingsService::new(directory.join("settings.json")).unwrap());
        let saver = SettingsSaver::new(poster());

        // 连续提交多个快照：中间版本可以整批被覆盖，但最终落盘的必须是最后一个。
        for volume in 0..64 {
            saver.submit(
                Some(store.clone()),
                AppSettings {
                    playback_volume: volume,
                    ..AppSettings::default()
                },
            );
        }

        assert_eq!(saver.flush(), None);
        assert_eq!(store.load().playback_volume, 63);

        // Drop 也会等最后一个快照落盘。
        saver.submit(
            Some(store.clone()),
            AppSettings {
                playback_volume: 7,
                ..AppSettings::default()
            },
        );
        drop(saver);
        assert_eq!(store.load().playback_volume, 7);

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn submitting_without_a_store_is_a_no_op() {
        let saver = SettingsSaver::new(poster());
        saver.submit(None, AppSettings::default());
        assert_eq!(saver.flush(), None);
    }
}
