//! 播放占用协调器。
//!
//! 对应旧版 `Services/MediaPlaybackCoordinator.cs`：协调预览播放与其他会读取同一媒体文件的后台任务
//! （缩略图生成、元数据读取）。播放期间，针对该文件的后台读取会等待播放暂停、结束、出错或切换到
//! 其他媒体后再继续，避免慢速磁盘上播放与后台读取互相争抢带宽与寻道。
//!
//! 本模块不依赖播放器实现：播放器只需在开始播放时取得一个 [`PlaybackLease`]，并在停止、结束、出错或
//! 切换时释放它（`Drop` 即释放）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};

/// 轮询取消与唤醒的间隔；播放状态变化时也会立即唤醒等待者。
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 协调预览播放与后台读取的协调器。内部状态由互斥锁保护，可跨线程共享。
#[derive(Debug, Default)]
pub struct MediaPlaybackCoordinator {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct State {
    /// 规范化后的路径 -> 当前占用计数。
    playing: HashMap<String, usize>,
}

impl MediaPlaybackCoordinator {
    /// 创建协调器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 该文件当前是否有预览正在播放。空白路径恒为 `false`。
    pub fn is_playing(&self, path: &str) -> bool {
        let Some(key) = normalize_key(path) else {
            return false;
        };

        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.playing.contains_key(&key)
    }

    /// 标记开始播放某个文件；重复调用会累加计数。返回的租约被丢弃时结束这一次播放占用。
    ///
    /// 空白路径返回 [`Error::Invalid`]。
    pub fn begin_playback(self: &Arc<Self>, path: &str) -> Result<PlaybackLease> {
        let key =
            normalize_key(path).ok_or_else(|| Error::Invalid("播放路径不能为空。".to_string()))?;

        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *state.playing.entry(key.clone()).or_insert(0) += 1;
        }

        Ok(PlaybackLease {
            owner: Arc::clone(self),
            key,
        })
    }

    /// 阻塞直到指定文件不再处于播放状态。若当前没有在播放则立即返回；
    /// `cancel` 已取消时返回 [`Error::Cancelled`]。
    pub fn wait_while_playing(&self, path: &str, cancel: &CancelToken) -> Result<()> {
        let Some(key) = normalize_key(path) else {
            return Ok(());
        };

        cancel.check()?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while state.playing.contains_key(&key) {
            cancel.check()?;
            let (next, _) = self
                .changed
                .wait_timeout(state, WAIT_POLL_INTERVAL)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next;
        }

        Ok(())
    }

    fn end_playback(&self, key: &str) {
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match state.playing.get_mut(key) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    return;
                }
                Some(_) => {
                    state.playing.remove(key);
                }
                None => return,
            }
        }

        self.changed.notify_all();
    }
}

/// 一次播放占用；丢弃时释放。
#[derive(Debug)]
pub struct PlaybackLease {
    owner: Arc<MediaPlaybackCoordinator>,
    key: String,
}

impl Drop for PlaybackLease {
    fn drop(&mut self) {
        self.owner.end_playback(&self.key);
    }
}

/// 把路径规范化为比较用的键：去首尾空白、词法绝对化（不访问文件系统）、忽略大小写。
///
/// 与旧版 `Path.GetFullPath` + `OrdinalIgnoreCase` 的意图一致；大小写不敏感用 Unicode 小写映射近似。
fn normalize_key(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let absolute = std::path::absolute(Path::new(trimmed))
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|_| trimmed.to_string());

    Some(absolute.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn blank_path_is_never_playing() {
        let coordinator = MediaPlaybackCoordinator::new();
        assert!(!coordinator.is_playing(""));
        assert!(!coordinator.is_playing("   "));
    }

    #[test]
    fn begin_playback_rejects_blank_path() {
        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        assert!(matches!(
            coordinator.begin_playback("  "),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn lease_marks_file_as_playing_until_dropped() {
        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let lease = coordinator.begin_playback("C:\\media\\clip.mp4").unwrap();
        assert!(coordinator.is_playing("C:\\media\\clip.mp4"));
        assert!(coordinator.is_playing("c:\\MEDIA\\clip.mp4"));
        assert!(!coordinator.is_playing("C:\\media\\other.mp4"));
        drop(lease);
        assert!(!coordinator.is_playing("C:\\media\\clip.mp4"));
    }

    #[test]
    fn nested_leases_are_reference_counted() {
        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let first = coordinator.begin_playback("clip.mp4").unwrap();
        let second = coordinator.begin_playback("clip.mp4").unwrap();
        drop(first);
        assert!(coordinator.is_playing("clip.mp4"));
        drop(second);
        assert!(!coordinator.is_playing("clip.mp4"));
    }

    #[test]
    fn wait_returns_immediately_when_not_playing() {
        let coordinator = MediaPlaybackCoordinator::new();
        let cancel = CancelToken::new();
        coordinator.wait_while_playing("clip.mp4", &cancel).unwrap();
        coordinator.wait_while_playing("", &cancel).unwrap();
    }

    #[test]
    fn wait_blocks_until_lease_is_released() {
        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let lease = coordinator.begin_playback("clip.mp4").unwrap();
        let cancel = CancelToken::new();

        let waiter = {
            let coordinator = Arc::clone(&coordinator);
            thread::spawn(move || coordinator.wait_while_playing("clip.mp4", &cancel))
        };

        thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished());
        drop(lease);
        waiter.join().unwrap().unwrap();
    }

    #[test]
    fn wait_returns_cancelled_when_token_is_cancelled() {
        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let _lease = coordinator.begin_playback("clip.mp4").unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(
            coordinator.wait_while_playing("clip.mp4", &cancel),
            Err(Error::Cancelled)
        ));
    }
}
