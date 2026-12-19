//! Thumbnail request scheduling for visible browse rows.

use std::collections::HashSet;
use std::ops::Range;

use frameshelf_core::cancel::CancelToken;

use super::{AppState, UiMessage};
use crate::thumbs::ThumbResult;

impl AppState {
    /// Called from the virtual grid whenever the visible row range changes.
    /// Requests thumbnails only for cards inside that range and drops pending
    /// requests that scrolled away.
    pub fn on_visible_rows(&mut self, rows: Range<usize>) {
        self.browse.visible_rows = rows.clone();
        let cols = self.browse.items_per_row.max(1);
        let start = rows.start.saturating_mul(cols);
        let end = rows.end.saturating_mul(cols).min(self.browse.items.len());
        let start = start.min(self.browse.items.len());
        let visible: Vec<i64> = self.browse.items[start..end]
            .iter()
            .filter(|item| !item.is_missing)
            .map(|item| item.record.id)
            .collect();
        let keep: HashSet<i64> = visible.iter().copied().collect();
        self.thumbs.drop_pending_except(|id| keep.contains(&id));

        let records: Vec<frameshelf_core::models::MediaRecord> = self.browse.items[start..end]
            .iter()
            .filter(|item| !item.is_missing)
            .map(|item| item.record.clone())
            .collect();
        self.request_thumbs_for_records(records);
    }

    /// Request thumbnail decoding for arbitrary records (browse cards and
    /// duplicate-window rows share the same cache and loader).
    pub fn request_thumbs_for_records(
        &mut self,
        records: Vec<frameshelf_core::models::MediaRecord>,
    ) {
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
            if let Some(token) = self.thumbs.issue(id) {
                let thumbs = thumbs.clone();
                let loader = loader.clone();
                let library = library.clone();
                let tx = self.mailbox_tx.clone();
                let name = format!("frameshelf-thumb-{id}");
                let work = move || {
                    let cancel = CancelToken::new();
                    let path = thumbs.thumbnail_path(&library, &record, &cancel);
                    let bitmap = match (path, loader) {
                        (Some(path), Some(loader)) => loader.load_thumbnail(&path),
                        _ => None,
                    };
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        let _ = s.thumbs.accept(ThumbResult {
                            media_id: id,
                            token,
                            bitmap,
                        });
                    })));
                };
                self.spawn_task(name, work);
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
        let bitmap = path.and_then(|path| loader.load_thumbnail(&path));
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
