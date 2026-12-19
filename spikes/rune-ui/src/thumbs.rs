//! 假缩略图流水线：后台任务生成 RGBA → 主线程写入 `Pixels` → LRU 缓存（默认 300 张），
//! 并丢弃过期请求（不再可见、被取消或被新 token 取代的请求）。

use std::collections::HashMap;
use std::sync::mpsc::Sender;

use rune::Pixels;
use rune::task;

pub const THUMB_W: u32 = 64;
pub const THUMB_H: u32 = 48;
pub const LRU_CAP: usize = 300;

/// 后台任务回传的消息。`token` 用来识别过期请求。
pub struct ThumbMessage {
    pub item: usize,
    pub token: u64,
    pub rgba: Vec<u8>,
}

/// 固定尺寸（64×48）的确定性假解码：每个条目有唯一的配色与斜条纹，便于肉眼区分。
pub fn fake_rgba(item: usize) -> Vec<u8> {
    let mut out = vec![0u8; (THUMB_W * THUMB_H * 4) as usize];
    let seed = (item as u32).wrapping_mul(2_654_435_761) ^ 0x9e37_79b9;
    let r0 = 40 + (seed & 0x7f);
    let g0 = 40 + ((seed >> 8) & 0x7f);
    let b0 = 60 + ((seed >> 16) & 0x7f);
    let stripe = ((seed >> 24) & 0x3f) as i32 + 20;
    for y in 0..THUMB_H {
        for x in 0..THUMB_W {
            let idx = ((y * THUMB_W + x) * 4) as usize;
            let band = if ((x as i32 + y as i32) % 32) < stripe {
                28
            } else {
                0
            };
            let shade = y * 2 / 3;
            let border = x == 0 || y == 0 || x + 1 == THUMB_W || y + 1 == THUMB_H;
            if border {
                out[idx] = 235;
                out[idx + 1] = 235;
                out[idx + 2] = 240;
            } else {
                out[idx] = (r0 + band + shade / 2).min(255) as u8;
                out[idx + 1] = (g0 + band + shade / 2).min(255) as u8;
                out[idx + 2] = (b0 + band + shade / 3).min(255) as u8;
            }
            out[idx + 3] = 255;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcceptOutcome {
    Accepted,
    Stale,
}

struct ThumbEntry {
    pixels: Pixels,
    step: u64,
}

/// 缩略图缓存与在途请求表。
pub struct ThumbStore {
    cap: usize,
    entries: HashMap<usize, ThumbEntry>,
    clock: u64,
    pending: HashMap<usize, u64>,
    next_token: u64,
    pub spawned: usize,
    pub spawn_failures: usize,
    pub accepted: usize,
    pub stale_dropped: usize,
    pub evicted: usize,
    pub stale_pending_dropped: usize,
}

impl ThumbStore {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            entries: HashMap::new(),
            clock: 0,
            pending: HashMap::new(),
            next_token: 1,
            spawned: 0,
            spawn_failures: 0,
            accepted: 0,
            stale_dropped: 0,
            evicted: 0,
            stale_pending_dropped: 0,
        }
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn contains(&self, item: usize) -> bool {
        self.entries.contains_key(&item)
    }

    pub fn pending_token(&self, item: usize) -> Option<u64> {
        self.pending.get(&item).copied()
    }

    pub fn get(&self, item: usize) -> Option<&Pixels> {
        self.entries.get(&item).map(|e| &e.pixels)
    }

    /// 命中缓存时刷新 LRU 时间戳并返回 `true`。
    pub fn touch(&mut self, item: usize) -> bool {
        self.clock += 1;
        let clock = self.clock;
        if let Some(entry) = self.entries.get_mut(&item) {
            entry.step = clock;
            true
        } else {
            false
        }
    }

    /// 预占一个请求：命中缓存（顺便刷新 LRU）或已有在途请求时返回 `None`。
    /// 返回 token 表示需要在后台生成并最终以同一个 token 调用 [`Self::accept`]。
    pub fn issue(&mut self, item: usize) -> Option<u64> {
        if self.touch(item) {
            return None;
        }
        if self.pending.contains_key(&item) {
            return None;
        }
        let token = self.next_token;
        self.next_token += 1;
        self.pending.insert(item, token);
        Some(token)
    }

    /// 生产入口：登记请求并通过 `rune::task::spawn` 在线程池生成 RGBA。
    pub fn request(&mut self, item: usize, sender: &Sender<ThumbMessage>) {
        let Some(token) = self.issue(item) else {
            return;
        };
        let tx = sender.clone();
        let result = task::spawn(format!("frameshelf-thumb-{item}"), move || {
            let rgba = fake_rgba(item);
            let _ = tx.send(ThumbMessage { item, token, rgba });
        });
        match result {
            Ok(()) => self.spawned += 1,
            Err(_) => {
                // 线程池拒绝时撤销在途登记，下次可见时还能重试。
                self.pending.remove(&item);
                self.spawn_failures += 1;
            }
        }
    }

    /// 接收后台结果：只有 item + token 仍与 `pending` 一致才写入 `Pixels` 并进入 LRU；
    /// 否则作为过期结果丢弃。
    pub fn accept(&mut self, msg: ThumbMessage) -> AcceptOutcome {
        if self.pending.get(&msg.item).copied() != Some(msg.token) {
            self.stale_dropped += 1;
            return AcceptOutcome::Stale;
        }
        self.pending.remove(&msg.item);
        let pixels = Pixels::from_rgba(THUMB_W, THUMB_H, msg.rgba);
        self.insert(msg.item, pixels);
        self.accepted += 1;
        AcceptOutcome::Accepted
    }

    fn insert(&mut self, item: usize, pixels: Pixels) {
        self.clock += 1;
        let step = self.clock;
        self.entries.insert(item, ThumbEntry { pixels, step });
        while self.entries.len() > self.cap {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.step)
                .map(|(&k, _)| k);
            match victim {
                Some(k) => {
                    self.entries.remove(&k);
                    self.evicted += 1;
                }
                None => break,
            }
        }
    }

    /// 丢弃不再需要的在途请求（例如它们已滚出可见范围）；这些请求之后返回的结果会被判为过期。
    pub fn drop_pending_except(&mut self, keep: impl Fn(usize) -> bool) -> usize {
        let before = self.pending.len();
        self.pending.retain(|&item, _| keep(item));
        let dropped = before - self.pending.len();
        self.stale_pending_dropped += dropped;
        dropped
    }

    /// 取消全部在途请求（例如切换筛选/重开列表时）。
    pub fn cancel_all(&mut self) -> usize {
        let n = self.pending.len();
        self.pending.clear();
        self.stale_pending_dropped += n;
        n
    }
}

impl Default for ThumbStore {
    fn default() -> Self {
        Self::new(LRU_CAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deliver(store: &mut ThumbStore, item: usize) -> AcceptOutcome {
        let token = store.issue(item).expect("should issue a request");
        store.accept(ThumbMessage {
            item,
            token,
            rgba: fake_rgba(item),
        })
    }

    #[test]
    fn lru_keeps_most_recently_used_and_evicts_oldest() {
        let mut store = ThumbStore::new(3);
        assert_eq!(deliver(&mut store, 1), AcceptOutcome::Accepted);
        assert_eq!(deliver(&mut store, 2), AcceptOutcome::Accepted);
        assert_eq!(deliver(&mut store, 3), AcceptOutcome::Accepted);
        // 访问 1，使 2 成为最久未使用
        assert!(store.touch(1));
        assert_eq!(deliver(&mut store, 4), AcceptOutcome::Accepted);
        assert_eq!(store.len(), 3);
        assert!(store.contains(1) && store.contains(3) && store.contains(4));
        assert!(!store.contains(2), "2 should be evicted as LRU");
        assert_eq!(store.evicted, 1);
        // 缓存命中不产生新请求
        assert_eq!(store.issue(1), None);
        let px = store.get(1).expect("cached pixels");
        assert_eq!(px.size(), (THUMB_W, THUMB_H));
    }

    #[test]
    fn stale_results_are_dropped_when_pending_is_cancelled_or_superseded() {
        let mut store = ThumbStore::new(4);
        let old = store.issue(7).unwrap();
        assert_eq!(store.cancel_all(), 1);
        // 取消后才到达的旧结果
        assert_eq!(
            store.accept(ThumbMessage {
                item: 7,
                token: old,
                rgba: fake_rgba(7)
            }),
            AcceptOutcome::Stale
        );
        assert!(!store.contains(7));
        assert_eq!(store.stale_dropped, 1);

        // 同一 item 重新请求并拿到新 token；旧 token 仍然迟到
        let new = store.issue(7).unwrap();
        assert_ne!(old, new);
        assert_eq!(
            store.accept(ThumbMessage {
                item: 7,
                token: old,
                rgba: fake_rgba(7)
            }),
            AcceptOutcome::Stale
        );
        assert_eq!(
            store.accept(ThumbMessage {
                item: 7,
                token: new,
                rgba: fake_rgba(7)
            }),
            AcceptOutcome::Accepted
        );
        assert!(store.contains(7));
        assert_eq!(store.len(), 1);

        // 滚出可见范围的请求被丢弃
        let far = store.issue(99).unwrap();
        assert_eq!(store.drop_pending_except(|item| item == 7), 1);
        assert_eq!(
            store.accept(ThumbMessage {
                item: 99,
                token: far,
                rgba: fake_rgba(99)
            }),
            AcceptOutcome::Stale
        );
        assert!(!store.contains(99));
    }

    #[test]
    fn lru_cap_300_holds_after_350_loads_without_panicking() {
        let mut store = ThumbStore::new(LRU_CAP);
        for item in 0..350 {
            assert_eq!(deliver(&mut store, item), AcceptOutcome::Accepted);
        }
        assert_eq!(store.len(), LRU_CAP);
        assert_eq!(store.evicted, 50);
        for item in 0..50 {
            assert!(!store.contains(item));
        }
        for item in 50..350 {
            assert!(store.contains(item));
        }
    }
}
