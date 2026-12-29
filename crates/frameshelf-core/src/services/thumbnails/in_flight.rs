use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};

use super::gate::{WAIT_POLL_INTERVAL, lock};
use super::service::ThumbnailService;

/// 等待同一条记录的共享生成任务的最长时间；超过后等待者放弃（leader 仍可继续）。
const IN_FLIGHT_WAIT_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone)]
pub(super) enum InFlightState {
    Pending,
    Done(Option<PathBuf>),
    Cancelled,
}

/// 同一条记录的并发请求共享的生成任务。
#[derive(Debug)]
pub(super) struct InFlight {
    pub(super) state: Mutex<InFlightState>,
    pub(super) changed: Condvar,
}

impl InFlight {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(InFlightState::Pending),
            changed: Condvar::new(),
        }
    }
}

/// 单飞 leader 的 RAII 守卫。
///
/// leader 在 `generate_core` 中 panic 或提前返回时，丢弃守卫会移除共享条目并把状态
/// 置为“已完成（无缩略图）”，等待者随即被唤醒；否则条目会永远停在 `Pending`，
/// 该记录此后再也无法生成缩略图。
pub(super) struct LeaderGuard<'a> {
    pub(super) service: &'a ThumbnailService,
    pub(super) key: String,
    pub(super) entry: Arc<InFlight>,
    pub(super) finished: bool,
}

impl Drop for LeaderGuard<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }

        {
            let mut in_flight = lock(&self.service.in_flight);
            if in_flight
                .get(&self.key)
                .is_some_and(|current| Arc::ptr_eq(current, &self.entry))
            {
                in_flight.remove(&self.key);
            }
        }

        let mut state = lock(&self.entry.state);
        if matches!(*state, InFlightState::Pending) {
            *state = InFlightState::Done(None);
            self.entry.changed.notify_all();
        }
    }
}

pub(super) fn wait_for_in_flight(
    entry: &InFlight,
    cancel: &CancelToken,
) -> Result<Option<PathBuf>> {
    let mut state = lock(&entry.state);
    let deadline = Instant::now() + IN_FLIGHT_WAIT_TIMEOUT;

    loop {
        match &*state {
            InFlightState::Pending => {
                cancel.check()?;
                if Instant::now() >= deadline {
                    // leader 卡在生成器里（Shell COM / libmpv 阻塞）时不让等待者无限期挂起。
                    return Err(Error::Other("等待缩略图生成超时。".to_string()));
                }
                let (next, _) = entry
                    .changed
                    .wait_timeout(state, WAIT_POLL_INTERVAL)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = next;
            }
            InFlightState::Done(path) => return Ok(path.clone()),
            InFlightState::Cancelled => return Err(Error::Cancelled),
        }
    }
}
