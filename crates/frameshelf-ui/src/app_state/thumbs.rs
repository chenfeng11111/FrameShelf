//! Thumbnail request scheduling for visible browse rows and duplicate rows.

use std::collections::HashSet;
use std::ops::Range;

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::MediaRecord;

use super::{AppState, UiMessage};
use crate::thumbs::ThumbResult;

/// Which cache a thumbnail request belongs to. Each window keeps its own
/// store so heavy requests in one window cannot evict covers in the other.
#[derive(Clone, Copy)]
pub(crate) enum ThumbSink {
    Browse,
    Duplicate { generation: u64 },
}

impl AppState {
    /// Called from the virtual grid whenever the visible range changes. The
    /// range contains visible item indices; requests thumbnails only for cards
    /// inside that range and drops pending browse requests that scrolled away.
    pub fn on_visible_rows(&mut self, rows: Range<usize>) {
        self.browse.visible_rows = rows;
        let visible: Vec<MediaRecord> = self.visible_browse_records();
        let keep: HashSet<i64> = visible.iter().map(|record| record.id).collect();
        self.thumbs.drop_pending_except(|id| keep.contains(&id));
        self.request_thumbs_for_records(visible);
    }

    /// Ensure every currently visible browse card has a cached or in-flight
    /// cover. Called from the poll hook so covers recover if evicted.
    pub fn ensure_browse_thumbnails(&mut self) {
        let records = self.visible_browse_records();
        if !records.is_empty() {
            self.request_thumbs_for_records(records);
        }
    }

    fn visible_browse_records(&self) -> Vec<MediaRecord> {
        // The virtual grid reports the index range of visible items (it expands
        // visible grid rows to item indices internally), not grid rows.
        let range = self.browse.visible_rows.clone();
        let len = self.browse.items.len();
        let end = range.end.min(len);
        let start = range.start.min(end);
        self.browse.items[start..end]
            .iter()
            .filter(|item| !item.is_missing)
            .map(|item| item.record.clone())
            .collect()
    }

    /// Request thumbnail decoding for main-window records.
    pub fn request_thumbs_for_records(&mut self, records: Vec<MediaRecord>) {
        self.request_thumbs_into(records, ThumbSink::Browse);
    }

    pub(crate) fn request_thumbs_into(&mut self, records: Vec<MediaRecord>, sink: ThumbSink) {
        let Some(services) = self.services() else {
            return;
        };
        let Some(thumbs) = services.thumbnails.clone() else {
            return;
        };
        let loader = services.thumbnail_loader.clone();
        let library = services.library.clone();
        for record in records {
            let id = record.id;
            let issued = match sink {
                ThumbSink::Browse => self.thumbs.issue_cancellable(id),
                ThumbSink::Duplicate { generation } => {
                    if self.duplicate_thumb_generation != generation {
                        continue;
                    }
                    self.duplicate
                        .as_mut()
                        .and_then(|duplicate| duplicate.thumbs.issue_cancellable(id))
                }
            };
            if let Some((token, cancel)) = issued {
                let thumbs = thumbs.clone();
                let loader = loader.clone();
                let library = library.clone();
                let tx = self.mailbox_tx.clone();
                let name = format!("frameshelf-thumb-{id}");
                let work = move || {
                    if cancel.is_cancelled() {
                        return;
                    }
                    let path = thumbs.thumbnail_path(&library, &record, &cancel);
                    if cancel.is_cancelled() {
                        return;
                    }
                    let bitmap = match (path, loader) {
                        (Some(path), Some(loader)) => loader.load_thumbnail(&path, &cancel),
                        _ => None,
                    };
                    if cancel.is_cancelled() {
                        return;
                    }
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        let result = ThumbResult {
                            media_id: id,
                            token,
                            bitmap,
                        };
                        match sink {
                            ThumbSink::Browse => {
                                let _ = s.thumbs.accept(result);
                            }
                            ThumbSink::Duplicate { generation } => {
                                if s.duplicate_thumb_generation != generation {
                                    return;
                                }
                                if let Some(duplicate) = s.duplicate.as_mut() {
                                    let _ = duplicate.thumbs.accept(result);
                                }
                            }
                        }
                    })));
                };
                if self.try_spawn_task(name, work).is_err() {
                    match sink {
                        ThumbSink::Browse => self.thumbs.release_pending(id, token),
                        ThumbSink::Duplicate { generation } => {
                            if self.duplicate_thumb_generation == generation
                                && let Some(duplicate) = self.duplicate.as_mut()
                            {
                                duplicate.thumbs.release_pending(id, token);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Synchronously decode a thumbnail (tests / snapshot scenes only).
    pub fn prime_thumb_sync(&mut self, media_id: i64) -> bool {
        let Some(services) = self.services() else {
            return false;
        };
        let Some(thumbs) = services.thumbnails.clone() else {
            return false;
        };
        let Some(record) = self
            .browse
            .items
            .iter()
            .find(|item| item.record.id == media_id)
            .map(|item| item.record.clone())
        else {
            return false;
        };
        let cancel = CancelToken::new();
        let path = thumbs.thumbnail_path(&services.library, &record, &cancel);
        let Some(loader) = services.thumbnail_loader.clone() else {
            return false;
        };
        let bitmap = path.and_then(|path| loader.load_thumbnail(&path, &cancel));
        match bitmap {
            Some(bitmap) => {
                let token = self
                    .thumbs
                    .issue(media_id)
                    .unwrap_or_else(|| self.thumbs.pending_token(media_id).unwrap_or(0));
                if token == 0 {
                    self.thumbs.insert_synthetic(
                        media_id,
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba,
                    );
                } else {
                    let _ = self.thumbs.accept(ThumbResult {
                        media_id,
                        token,
                        bitmap: Some(bitmap),
                    });
                }
                true
            }
            None => false,
        }
    }

    pub fn poll_thumbs_from_mailbox_for_test(&mut self) -> bool {
        self.poll_messages()
    }
}
