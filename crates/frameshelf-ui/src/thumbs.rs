//! UI-side decoded thumbnail cache (LRU ~300) with request tokens.
//!
//! Mirrors the legacy `ThumbnailLoader`: only visible cards are requested,
//! stale/superseded results are dropped, and missing/failed items are not
//! requested again during the same session.

use std::collections::{HashMap, HashSet};

use frameshelf_core::cancel::CancelToken;
use rune::Pixels;

pub const LRU_CAP: usize = 300;

#[derive(Clone, Debug)]
pub struct RgbaBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RgbaBitmap {
    pub fn into_pixels(self) -> Pixels {
        Pixels::from_rgba(self.width, self.height, self.rgba)
    }
}

pub struct ThumbResult {
    pub media_id: i64,
    pub token: u64,
    pub bitmap: Option<RgbaBitmap>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcceptOutcome {
    Accepted,
    Failed,
    Stale,
}

struct ThumbEntry {
    pixels: Pixels,
    step: u64,
}

struct PendingRequest {
    token: u64,
    cancel: CancelToken,
}

pub struct ThumbStore {
    cap: usize,
    entries: HashMap<i64, ThumbEntry>,
    failed: HashSet<i64>,
    clock: u64,
    pending: HashMap<i64, PendingRequest>,
    next_token: u64,
    pub spawned: usize,
    pub accepted: usize,
    pub stale_dropped: usize,
    pub evicted: usize,
}

impl ThumbStore {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            entries: HashMap::new(),
            failed: HashSet::new(),
            clock: 0,
            pending: HashMap::new(),
            next_token: 1,
            spawned: 0,
            accepted: 0,
            stale_dropped: 0,
            evicted: 0,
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

    pub fn get(&self, media_id: i64) -> Option<&Pixels> {
        self.entries.get(&media_id).map(|entry| &entry.pixels)
    }

    pub fn is_failed(&self, media_id: i64) -> bool {
        self.failed.contains(&media_id)
    }

    pub fn pending_token(&self, media_id: i64) -> Option<u64> {
        self.pending.get(&media_id).map(|request| request.token)
    }

    /// True when no cached bitmap, in-flight request or recorded failure exists.
    pub fn needs_load(&self, media_id: i64) -> bool {
        !self.entries.contains_key(&media_id)
            && !self.failed.contains(&media_id)
            && !self.pending.contains_key(&media_id)
    }

    pub fn set_cap(&mut self, cap: usize) {
        self.cap = cap.max(1);
        self.evict_over_cap();
    }

    pub fn touch(&mut self, media_id: i64) -> bool {
        self.clock += 1;
        let clock = self.clock;
        if let Some(entry) = self.entries.get_mut(&media_id) {
            entry.step = clock;
            true
        } else {
            false
        }
    }

    /// Reserve a request for `media_id`. Returns a token when a background
    /// load should be started, or `None` if cached/pending/already failed.
    pub fn issue(&mut self, media_id: i64) -> Option<u64> {
        self.issue_cancellable(media_id).map(|(token, _)| token)
    }

    /// Like [`Self::issue`], but also returns the cancellation token that
    /// [`Self::drop_pending_except`], [`Self::cancel_all`] and
    /// [`Self::release_pending`] cancel when the request is abandoned.
    pub fn issue_cancellable(&mut self, media_id: i64) -> Option<(u64, CancelToken)> {
        if self.touch(media_id) || self.failed.contains(&media_id) {
            return None;
        }
        if self.pending.contains_key(&media_id) {
            return None;
        }
        let token = self.next_token;
        self.next_token += 1;
        let cancel = CancelToken::new();
        self.pending.insert(
            media_id,
            PendingRequest {
                token,
                cancel: cancel.clone(),
            },
        );
        Some((token, cancel))
    }

    pub fn accept(&mut self, result: ThumbResult) -> AcceptOutcome {
        if self.pending_token(result.media_id) != Some(result.token) {
            self.stale_dropped += 1;
            return AcceptOutcome::Stale;
        }
        self.pending.remove(&result.media_id);
        match result.bitmap {
            Some(bitmap) => {
                let pixels = bitmap.into_pixels();
                self.insert(result.media_id, pixels);
                self.accepted += 1;
                AcceptOutcome::Accepted
            }
            None => {
                self.failed.insert(result.media_id);
                AcceptOutcome::Failed
            }
        }
    }

    /// Drop a pending request whose background task could not be started,
    /// cancelling its token so no stale result is kept around.
    pub fn release_pending(&mut self, media_id: i64, token: u64) {
        if self.pending_token(media_id) == Some(token)
            && let Some(request) = self.pending.remove(&media_id)
        {
            request.cancel.cancel();
        }
    }

    fn insert(&mut self, media_id: i64, pixels: Pixels) {
        self.clock += 1;
        let step = self.clock;
        self.entries.insert(media_id, ThumbEntry { pixels, step });
        self.evict_over_cap();
    }

    fn evict_over_cap(&mut self) {
        while self.entries.len() > self.cap {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.step)
                .map(|(&id, _)| id);
            match victim {
                Some(id) => {
                    self.entries.remove(&id);
                    self.evicted += 1;
                }
                None => break,
            }
        }
    }

    /// Drop pending requests whose media id is no longer visible and cancel
    /// their in-flight generation so discarded cards do not block current ones.
    pub fn drop_pending_except(&mut self, keep: impl Fn(i64) -> bool) -> usize {
        let before = self.pending.len();
        self.pending.retain(|&id, request| {
            if keep(id) {
                true
            } else {
                request.cancel.cancel();
                false
            }
        });
        before - self.pending.len()
    }

    pub fn cancel_all(&mut self) -> usize {
        let count = self.pending.len();
        for (_, request) in self.pending.drain() {
            request.cancel.cancel();
        }
        count
    }

    /// Forget cached/failed state (e.g. after reloading thumbnails).
    pub fn clear(&mut self) {
        self.cancel_all();
        self.entries.clear();
        self.failed.clear();
    }

    /// Invalidate one media item so its thumbnail will be requested again
    /// (used after changing its custom cover).
    pub fn invalidate(&mut self, media_id: i64) {
        self.entries.remove(&media_id);
        self.failed.remove(&media_id);
        if let Some(request) = self.pending.remove(&media_id) {
            request.cancel.cancel();
        }
    }

    /// Mark a synthetic bitmap as cached (used by snapshot scenes and tests).
    pub fn insert_synthetic(&mut self, media_id: i64, width: u32, height: u32, rgba: Vec<u8>) {
        let pixels = Pixels::from_rgba(width, height, rgba);
        self.clock += 1;
        let step = self.clock;
        self.entries.insert(media_id, ThumbEntry { pixels, step });
        self.evict_over_cap();
    }
}

impl Default for ThumbStore {
    fn default() -> Self {
        Self::new(LRU_CAP)
    }
}

impl Drop for ThumbStore {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap() -> RgbaBitmap {
        RgbaBitmap {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        }
    }

    fn deliver(store: &mut ThumbStore, id: i64) -> AcceptOutcome {
        let token = store.issue(id).expect("token");
        store.spawned += 1;
        store.accept(ThumbResult {
            media_id: id,
            token,
            bitmap: Some(bitmap()),
        })
    }

    #[test]
    fn lru_evicts_oldest_and_respects_cap() {
        let mut store = ThumbStore::new(3);
        for id in 1..=3 {
            assert_eq!(deliver(&mut store, id), AcceptOutcome::Accepted);
        }
        assert!(store.touch(1));
        assert_eq!(deliver(&mut store, 4), AcceptOutcome::Accepted);
        assert_eq!(store.len(), 3);
        assert!(store.get(2).is_none());
        assert!(store.get(1).is_some());
    }

    #[test]
    fn stale_results_and_failures_are_handled() {
        let mut store = ThumbStore::new(4);
        let old = store.issue(7).unwrap();
        store.cancel_all();
        assert_eq!(
            store.accept(ThumbResult {
                media_id: 7,
                token: old,
                bitmap: Some(bitmap())
            }),
            AcceptOutcome::Stale
        );
        let new = store.issue(7).unwrap();
        assert_eq!(
            store.accept(ThumbResult {
                media_id: 7,
                token: new,
                bitmap: None
            }),
            AcceptOutcome::Failed
        );
        assert!(store.is_failed(7));
        assert_eq!(store.issue(7), None);
    }

    #[test]
    fn needs_load_and_set_cap_track_cache_state() {
        let mut store = ThumbStore::new(2);
        assert!(store.needs_load(1));
        let token = store.issue(1).unwrap();
        assert!(!store.needs_load(1));
        store.accept(ThumbResult {
            media_id: 1,
            token,
            bitmap: Some(bitmap()),
        });
        assert!(!store.needs_load(1));
        assert_eq!(deliver(&mut store, 2), AcceptOutcome::Accepted);
        store.set_cap(1);
        assert_eq!(store.len(), 1);
        assert!(store.get(1).is_none());
        assert!(store.get(2).is_some());
        store.invalidate(2);
        assert!(store.needs_load(2));
    }

    #[test]
    fn abandoning_pending_requests_cancels_only_dropped_or_released_ones() {
        let mut store = ThumbStore::new(4);
        let (_, drop_cancel) = store.issue_cancellable(1).unwrap();
        let (keep_token, keep_cancel) = store.issue_cancellable(2).unwrap();
        let (release_token, release_cancel) = store.issue_cancellable(3).unwrap();

        assert_eq!(1, store.drop_pending_except(|id| id == 2 || id == 3));
        assert!(drop_cancel.is_cancelled());
        assert!(!keep_cancel.is_cancelled());
        assert!(!release_cancel.is_cancelled());
        assert!(store.pending_token(1).is_none());
        assert_eq!(Some(keep_token), store.pending_token(2));

        store.release_pending(3, release_token);
        assert!(release_cancel.is_cancelled());
        assert!(store.pending_token(3).is_none());

        store.release_pending(2, keep_token + 100);
        assert!(!keep_cancel.is_cancelled());
        assert_eq!(Some(keep_token), store.pending_token(2));

        store.invalidate(2);
        assert!(keep_cancel.is_cancelled());
        assert_eq!(0, store.pending_len());
    }

    #[test]
    fn cancel_all_and_clear_cancel_in_flight_tokens() {
        let mut store = ThumbStore::new(4);
        let (_, first) = store.issue_cancellable(1).unwrap();
        let (_, second) = store.issue_cancellable(2).unwrap();

        assert_eq!(2, store.cancel_all());
        assert!(first.is_cancelled());
        assert!(second.is_cancelled());
        assert_eq!(0, store.pending_len());

        let (_, third) = store.issue_cancellable(3).unwrap();
        store.clear();
        assert!(third.is_cancelled());
        assert_eq!(0, store.pending_len());
    }
}
