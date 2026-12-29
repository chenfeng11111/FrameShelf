use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::cancel::CancelToken;
use crate::error::Result;

/// 等待串行锁或并发请求时的轮询间隔，用于及时响应取消。
pub(super) const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(50);

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 可取消的计数信号量（对应旧版 `SemaphoreSlim` 的 `WaitAsync(cancellationToken)`）。
///
/// 同步 API 中等待许可时按短间隔轮询取消令牌，避免调用方取消后仍一直阻塞。
#[derive(Debug)]
pub(super) struct Gate {
    available: Mutex<usize>,
    changed: Condvar,
}

impl Gate {
    /// 只有一个许可的互斥锁。
    pub(super) fn new() -> Self {
        Self::with_permits(1)
    }

    pub(super) fn with_permits(permits: usize) -> Self {
        Self {
            available: Mutex::new(permits.max(1)),
            changed: Condvar::new(),
        }
    }

    pub(super) fn acquire(&self, cancel: &CancelToken) -> Result<GateGuard<'_>> {
        cancel.check()?;
        let mut available = lock(&self.available);

        loop {
            if *available > 0 {
                *available -= 1;
                return Ok(GateGuard { gate: self });
            }

            cancel.check()?;
            let (next, _) = self
                .changed
                .wait_timeout(available, WAIT_POLL_INTERVAL)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            available = next;
        }
    }

    fn release(&self) {
        let mut available = lock(&self.available);
        *available += 1;
        self.changed.notify_all();
    }
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

/// 持有 [`Gate`] 期间保持互斥；丢弃时释放。
pub(super) struct GateGuard<'a> {
    gate: &'a Gate,
}

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        self.gate.release();
    }
}
