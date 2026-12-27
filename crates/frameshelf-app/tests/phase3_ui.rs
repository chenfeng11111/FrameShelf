//! Phase 3 Rune UI headless tests: main window, browsing, tags/ratings,
//! dialogs, import/organize flows, drag/drop and the duplicate window.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    DuplicateCandidate, DuplicateGroupVisualKind, DuplicateScanResult, MediaKind,
    MediaLocationKind, MediaMetadata, MediaQuery, MediaRecord, TagMatchMode,
};
use frameshelf_core::rules::natural_sort::PortableNaturalComparer;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_core::store::SqliteLibraryStore;
use frameshelf_core::traits::{
    LibraryBackend, MetadataReader, RecycleBin, ThumbnailFingerprinter, ThumbnailProvider,
};
use frameshelf_ui::app_state::{AppState, FolderKey};
use frameshelf_ui::services::{
    AppServices, ImageBitmapLoader, LibraryServices, ThumbnailBitmapLoader,
};
use frameshelf_ui::thumbs::RgbaBitmap;
use frameshelf_ui::views::left::folder_node_key;
use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use tempfile::TempDir;

const TS: &str = "2024-01-01T00:00:00.0000000+00:00";
const DT: f64 = 1.0 / 60.0;

// ── Fakes ──────────────────────────────────────────────────────────────────

struct FakeThumbProvider;
impl ThumbnailProvider for FakeThumbProvider {
    fn thumbnail_path(
        &self,
        _library: &frameshelf_core::models::Library,
        record: &MediaRecord,
        _cancel: &CancelToken,
    ) -> Option<PathBuf> {
        Some(PathBuf::from(format!("thumb-{}.jpg", record.id)))
    }
}

struct FakeThumbLoader;
impl ThumbnailBitmapLoader for FakeThumbLoader {
    fn load_thumbnail(&self, _path: &Path, _cancel: &CancelToken) -> Option<RgbaBitmap> {
        Some(RgbaBitmap {
            width: 8,
            height: 8,
            rgba: vec![200; 8 * 8 * 4],
        })
    }
}

struct FakeImageLoader;
impl ImageBitmapLoader for FakeImageLoader {
    fn load_image(&self, _path: &Path, _max: u32, _cancel: &CancelToken) -> Option<RgbaBitmap> {
        Some(RgbaBitmap {
            width: 16,
            height: 16,
            rgba: vec![120; 16 * 16 * 4],
        })
    }
}

struct FakeMetadataReader;
impl MetadataReader for FakeMetadataReader {
    fn extract(
        &self,
        file_path: &Path,
        _kind: MediaKind,
        _cancel: &CancelToken,
    ) -> frameshelf_core::Result<Option<MediaMetadata>> {
        let name = file_path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let duration_ms = if name.starts_with("dupa") {
            5000
        } else if name.starts_with("dupb") {
            5200
        } else if name.starts_with("other") {
            8000
        } else if name.contains("clip") {
            5000
        } else {
            1200
        };
        Ok(Some(MediaMetadata {
            width: Some(1280),
            height: Some(720),
            duration_ms: Some(duration_ms),
            video_codec: Some("AVC".to_string()),
            audio_codec: Some("AAC".to_string()),
            bitrate: Some(1_500_000),
            frame_rate: Some(30.0),
            extracted_at: TS.to_string(),
        }))
    }
}

struct FakeFingerprinter;
impl ThumbnailFingerprinter for FakeFingerprinter {
    fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64> {
        let text = thumbnail_path.to_string_lossy();
        let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
        Some(digits.parse::<u64>().unwrap_or(1))
    }
}

struct FakeRecycleBin;
impl RecycleBin for FakeRecycleBin {
    fn send_to_recycle_bin(
        &self,
        path: &Path,
        cancel: &CancelToken,
    ) -> frameshelf_core::Result<frameshelf_core::traits::DeleteOutcome> {
        cancel.check()?;
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else if path.is_file() {
            fs::remove_file(path)?;
        }
        Ok(frameshelf_core::traits::DeleteOutcome::Recycled)
    }
}

fn fake_services(
    library: frameshelf_core::models::Library,
    store: Arc<SqliteLibraryStore>,
) -> Arc<LibraryServices> {
    let backend: Arc<dyn LibraryBackend> = store;
    Arc::new(LibraryServices {
        library,
        backend,
        thumbnails: Some(Arc::new(FakeThumbProvider)),
        metadata_reader: Some(Arc::new(FakeMetadataReader)),
        metadata_reader_error: None,
        fingerprinter: Some(Arc::new(FakeFingerprinter)),
        recycle_bin: Some(Arc::new(FakeRecycleBin)),
        thumbnail_loader: Some(Arc::new(FakeThumbLoader)),
        image_loader: Some(Arc::new(FakeImageLoader)),
        playback: Arc::new(MediaPlaybackCoordinator::new()),
        name_comparer: Arc::new(PortableNaturalComparer),
    })
}

// ── Fixtures & helpers ─────────────────────────────────────────────────────

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    library: frameshelf_core::models::Library,
    store: Arc<SqliteLibraryStore>,
    ids: HashMap<String, i64>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("MediaLibrary");
        let library =
            frameshelf_core::services::library::create(root.to_str().unwrap(), name).unwrap();
        let store = frameshelf_core::services::library::open_store(&library).unwrap();
        Self {
            _temp: temp,
            root,
            library,
            store,
            ids: HashMap::new(),
        }
    }

    fn add_file(&mut self, relative: &str, kind: MediaKind, content: &[u8]) -> i64 {
        let full = self.root.join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, content).unwrap();
        let file_name = full.file_name().unwrap().to_string_lossy().into_owned();
        let folder = relative
            .rsplit_once(['\\', '/'])
            .map(|(folder, _)| folder.replace('/', "\\"))
            .unwrap_or_default();
        let record = MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path: relative.replace('/', "\\"),
            folder,
            file_name: file_name.clone(),
            kind,
            size_bytes: content.len() as i64,
            last_write_time: TS.to_string(),
            imported_at: TS.to_string(),
            rating: 0,
        };
        let inserted = self.store.add_media(&[record]).unwrap();
        let id = inserted[0].id;
        self.ids.insert(file_name, id);
        id
    }

    fn services(&self) -> Arc<LibraryServices> {
        fake_services(self.library.clone(), self.store.clone())
    }

    fn state(&self) -> AppState {
        let mut state = AppState::default();
        state
            .install_library_services_sync(self.services())
            .unwrap();
        state
    }
}

fn runtime_with(state: AppState) -> Runtime<AppState> {
    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 800.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(state)
        .headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn wait_until(
    rt: &mut Runtime<AppState>,
    label: &str,
    mut condition: impl FnMut(&AppState) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        rt.frame(DT);
        if condition(&rt.state) {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {label}; status={:?}",
                rt.state.status_text()
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn frame(rt: &mut Runtime<AppState>) {
    rt.frame(DT);
}

fn elem_text(rt: &Runtime<AppState>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text.or(e.label).or(e.accessible_name))
}

fn text_exists(rt: &Runtime<AppState>, needle: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.text)
        .any(|text| text.contains(needle))
}

fn key(rt: &mut Runtime<AppState>, key: Key) {
    rt.key(KeyEvent::from(key));
    rt.frame(DT);
}

fn key_mods(rt: &mut Runtime<AppState>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(DT);
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[test]
fn empty_state_renders_columns_and_new_library_dialog_validates() {
    let mut rt = runtime_with(AppState::default());
    let left = rt.presented("pane-left").expect("left").0;
    let center = rt.presented("pane-center").expect("center").0;
    let right = rt.presented("pane-right").expect("right").0;
    assert!(left[0] < center[0] && center[0] < right[0]);
    assert!(elem_text(&rt, "app-title").unwrap_or_default().is_empty());
    assert!(text_exists(&rt, "尚未打开资源库"));
    assert!(rt.find("empty-new-library").is_some());
    assert!(rt.find("empty-open-library").is_some());
    assert_eq!(rt.window_title(), Some("FrameShelf"));

    rt.click("toolbar-new-library");
    frame(&mut rt);
    assert!(rt.find("dialog-new-library").is_some());
    rt.click("dialog-ok");
    frame(&mut rt);
    assert!(
        elem_text(&rt, "new-library-error")
            .unwrap_or_default()
            .contains("请选择资源库文件夹")
    );
    rt.click("dialog-cancel");
    frame(&mut rt);
    assert!(rt.find("dialog-new-library").is_none());
}

#[test]
fn duration_sort_indexes_the_selected_folder_and_reorders_after_measuring() {
    let mut fx = Fixture::new("时长排序");
    fx.add_file("视频/z_short.mp4", MediaKind::Video, b"1");
    fx.add_file("视频/clip_mid.mp4", MediaKind::Video, b"22");
    fx.add_file("视频/other_long.mp4", MediaKind::Video, b"333");

    let mut rt = runtime_with(fx.state());

    // 汇总视图没有自己的文件夹：不会读取时长，只提示用户选择文件夹。
    rt.update(|s, _| {
        s.set_sort(frameshelf_core::models::MediaSortField::Duration, false);
    });
    wait_until(&mut rt, "aggregate duration hint", |s| {
        !s.browse.is_loading && s.status_text().contains("汇总视图")
    });
    assert!(rt.state.progress.metadata_index.scope.is_none());

    // 选中真实文件夹后，后台索引测量时长，完成时按完整时长重新排序一次。
    rt.update(|s, _| s.select_folder(FolderKey::library("视频")));
    wait_until(&mut rt, "duration indexed and reordered", |s| {
        let names: Vec<&str> = s
            .browse
            .items
            .iter()
            .map(|item| item.record.file_name.as_str())
            .collect();
        !s.browse.is_loading
            && names.as_slice() == ["z_short.mp4", "clip_mid.mp4", "other_long.mp4"]
    });
    assert!(rt.state.status_text().contains("已读取 3 个视频的时长"));
    assert!(rt.state.progress.metadata_index.text.is_empty());
}

#[test]
fn open_library_browse_folder_filter_search_sort_zoom_selection_and_thumbs() {
    let mut fx = Fixture::new("测试资源库");
    let a_id = fx.add_file("旅行/a.jpg", MediaKind::Image, b"aaa");
    let b_id = fx.add_file("旅行/b.jpg", MediaKind::Image, b"bbbb");
    let clip_id = fx.add_file("视频/clip.mp4", MediaKind::Video, b"clip-data");
    let group = fx.store.create_tag_group("地点").unwrap();
    let tag = fx.store.create_tag("旅行", Some(group.id)).unwrap();
    fx.store.add_tag_to_media(&[b_id], tag.id).unwrap();
    fx.store.add_tag_to_media(&[clip_id], tag.id).unwrap();

    let mut rt = runtime_with(fx.state());
    assert_eq!(rt.state.library.window_title(), "FrameShelf");
    rt.frame(0.0);
    assert_eq!(rt.window_title(), Some("FrameShelf"));
    assert_eq!(rt.state.browse.items.len(), 3);
    assert_eq!(rt.state.folder_tree.roots.len(), 2);
    assert_eq!(elem_text(&rt, "app-title").as_deref(), Some("测试资源库"));
    assert!(
        elem_text(&rt, "browse-result-count")
            .unwrap_or_default()
            .contains("3 项媒体")
    );

    let search_width = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("search-input"))
        .map(|e| e.rect[2])
        .expect("search-input exists");
    assert!(
        search_width >= 180.0,
        "search input must not collapse in the toolbar at 1280px: width={search_width}"
    );

    // Thumbnails load asynchronously for visible cards; all three cards mount.
    wait_until(&mut rt, "thumbnails", |s| !s.thumbs.is_empty());
    assert!(rt.find(&format!("card-{a_id}")).is_some());
    assert!(rt.find(&format!("card-{clip_id}")).is_some());
    assert!(rt.find(&format!("thumb-{a_id}")).is_some());

    // Folder tree click filters to that folder (direct children only).
    let travel_key = folder_node_key(&FolderKey::library("旅行"));
    assert!(
        rt.find(&travel_key).is_some(),
        "travel node key {travel_key}"
    );
    rt.click(&travel_key);
    wait_until(&mut rt, "folder filter", |s| {
        s.browse.items.len() == 2 && s.folder_tree.selected == FolderKey::library("旅行")
    });
    assert!(rt.find(&format!("card-{a_id}")).is_some());
    assert!(rt.find(&format!("card-{b_id}")).is_some());
    assert!(rt.find(&format!("card-{clip_id}")).is_none());
    assert!(
        elem_text(&rt, "browse-result-count")
            .unwrap_or_default()
            .contains("2 项媒体")
    );

    // Back to all media.
    rt.click("folder-node-root");
    wait_until(&mut rt, "all media", |s| s.browse.items.len() == 3);

    // Search through the real TextInput (ASCII, Enter submits).
    rt.click("search-input");
    frame(&mut rt);
    rt.key(KeyEvent::from(Key::Text("clip".to_string())));
    rt.frame(DT);
    rt.key(KeyEvent::from(Key::Enter));
    wait_until(&mut rt, "search result", |s| {
        s.browse.items.len() == 1 && s.browse.items[0].record.id == clip_id
    });
    rt.click("browse-clear-filters");
    wait_until(&mut rt, "clear filters", |s| s.browse.items.len() == 3);

    // Sort popup: field list and ascending/descending are selected in separate sections.
    rt.click("browse-sort");
    frame(&mut rt);
    assert!(rt.find("sort-popup").is_some());
    rt.click("sort-field-size");
    wait_until(&mut rt, "sort size field", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Size
    });
    frame(&mut rt);
    assert!(rt.find("sort-popup").is_some());
    rt.click("sort-direction-desc");
    wait_until(&mut rt, "sort size descending", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Size
            && s.browse.sort_descending
    });
    rt.frame(0.0);
    key(&mut rt, Key::Escape);
    assert!(rt.find("sort-popup").is_none());
    assert!(rt.find("browse-sort-dir").is_none());

    // Zoom updates items per row and persists into settings.
    rt.update(|s, tx| s.set_items_per_row_anchored(3, tx));
    rt.frame(0.0);
    assert_eq!(rt.state.browse.items_per_row, 3);
    assert_eq!(rt.state.settings.items_per_row, 3);

    // Click card selects, keyboard arrow moves selection, Ctrl+A selects all.
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    assert_eq!(rt.state.browse.selection.primary, Some(a_id));
    rt.update(|_, tx| tx.focus("pane-center", true));
    rt.frame(0.0);
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert_eq!(rt.state.browse.selection.selected_count(), 3);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.browse.selection.selected_count(), 0);

    // Select the video: metadata extraction fills detail fields.
    rt.update(|s, _| s.select_single(clip_id));
    frame(&mut rt);
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip_id)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    rt.frame(0.0);
    let resolution = elem_text(&rt, "detail-field-宽 / 高").unwrap_or_default();
    assert!(resolution.contains("1280"), "resolution={resolution:?}");
    let duration = elem_text(&rt, "detail-field-时长").unwrap_or_default();
    assert!(duration.contains("00:05"), "duration={duration:?}");
    assert!(rt.find("detail-media-info").is_some());
    assert!(rt.find("play-toggle").is_some());
    assert!(rt.find("rating-note-button").is_some());
}

#[test]
fn rating_tag_picker_and_rating_note_flow() {
    let mut fx = Fixture::new("标签评分库");
    let a_id = fx.add_file("a.jpg", MediaKind::Image, b"a");
    let group = fx.store.create_tag_group("场景").unwrap();
    let tag = fx.store.create_tag("海边", Some(group.id)).unwrap();
    fx.store.add_tag_to_media(&[a_id], tag.id).unwrap();

    let settings_path = fx._temp.path().join("settings.json");
    let settings_service = Arc::new(AppSettingsService::new(&settings_path).unwrap());
    let mut state = fx.state();
    state.app_services = AppServices {
        settings_store: Some(settings_service.clone()),
        name_comparer: Arc::new(PortableNaturalComparer),
        factory: state.app_services.factory.clone(),
        playback_backend: None,
        window_activator: None,
        shell_actions: None,
        update_backend: None,
    };
    let mut rt = runtime_with(state);
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    wait_until(&mut rt, "tag chip", |s| {
        s.assigned_tags().iter().any(|(tag, _)| tag.name == "海边")
    });
    rt.frame(0.0);
    assert!(rt.find(&format!("tag-chip-{}", tag.id)).is_some());
    assert!(rt.find(&format!("tag-row-{}", tag.id)).is_some());
    assert!(rt.find(&format!("tag-section-{}", group.id)).is_some());

    // Scroll detail to the rating row (long details live in a scroll viewport).
    rt.update(|_, tx| tx.scroll_into_view("detail-rating"));
    frame(&mut rt);
    frame(&mut rt);
    // Rating star click persists and updates summary.
    rt.click("rating-star-3");
    frame(&mut rt);
    assert_eq!(rt.state.primary_rating(), 3);
    assert!(
        elem_text(&rt, "rating-summary")
            .unwrap_or_default()
            .contains("3 星")
    );
    wait_until(&mut rt, "rating persisted", |s| {
        s.services()
            .and_then(|svc| svc.backend.query_media(&MediaQuery::default()).ok())
            .and_then(|records| records.into_iter().find(|r| r.id == a_id))
            .is_some_and(|r| r.rating == 3)
    });
    // Clicking the same star clears rating.
    rt.click("rating-star-3");
    frame(&mut rt);
    assert_eq!(rt.state.primary_rating(), 0);

    // Rating note dialog saves normalized text into the current library.
    rt.click("rating-note-button");
    frame(&mut rt);
    assert!(rt.find("dialog-rating-note").is_some());
    rt.key(KeyEvent::from(Key::Text("  很棒的素材  ".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    frame(&mut rt);
    assert_eq!(rt.state.library.rating_note, "很棒的素材");
    assert!(rt.find("dialog-rating-note").is_none());
    assert_eq!(
        rt.state
            .services()
            .and_then(|svc| svc.backend.get_rating_note().ok()),
        Some("很棒的素材".to_string())
    );

    // Remove tag from detail chip; add it back via the tag picker dialog.
    rt.click(&format!("tag-chip-remove-{}", tag.id));
    wait_until(&mut rt, "tag removed", |s| {
        s.item_by_id(a_id).is_some_and(|item| item.tags.is_empty())
    });
    rt.frame(0.0);
    rt.click("add-tags-button");
    frame(&mut rt);
    assert!(rt.find("dialog-tag-picker").is_some());
    rt.click(&format!("tag-picker-item-{}", tag.id));
    frame(&mut rt);
    assert!(rt.state
        .dialog
        .as_ref()
        .is_some_and(|d| matches!(d, frameshelf_ui::app_state::DialogState::TagPicker(p) if p.checked_new.contains(&tag.id))));
    rt.click("dialog-ok");
    wait_until(&mut rt, "tag added", |s| {
        s.item_by_id(a_id)
            .is_some_and(|item| item.tags.iter().any(|t| t.id == tag.id))
    });
    assert!(rt.find("dialog-tag-picker").is_none());

    // Tag filter dropdown: open the list, multi-select a tag, and switch AND/OR mode inside it.
    rt.click("browse-tag-filter");
    frame(&mut rt);
    assert!(rt.find("tag-filter-popup").is_some());
    rt.click(&format!("filter-tag-{}", tag.id));
    wait_until(&mut rt, "tag filter", |s| {
        s.browse.checked_tag_ids.contains_key(&tag.id) && s.browse.items.len() == 1
    });
    rt.frame(0.0);
    assert!(rt.find("tag-filter-popup").is_some());
    rt.click("browse-tag-match-any");
    wait_until(&mut rt, "tag match any", |s| {
        s.browse.tag_match == TagMatchMode::Any
    });
    rt.frame(0.0);
    rt.click("browse-tag-match-all");
    wait_until(&mut rt, "tag match all", |s| {
        s.browse.tag_match == TagMatchMode::All
    });
}

#[test]
fn about_dialog_shows_version_license_and_third_party_links() {
    let mut rt = runtime_with(AppState::default());
    rt.click("toolbar-about");
    frame(&mut rt);
    assert!(rt.find("dialog-message").is_some());
    assert!(
        elem_text(&rt, "dialog-message-title")
            .unwrap_or_default()
            .contains("关于 FrameShelf")
    );
    let body = elem_text(&rt, "dialog-message-body").unwrap_or_default();
    for needle in [
        env!("CARGO_PKG_VERSION"),
        "GPL-2.0-or-later",
        "mpv",
        "FFmpeg",
        "https://github.com/mpv-player/mpv",
        "https://github.com/FFmpeg/FFmpeg",
        "THIRD_PARTY_NOTICES.md",
        "sources/",
    ] {
        assert!(
            body.contains(needle),
            "about body missing {needle:?}: {body}"
        );
    }
    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| m.kind == frameshelf_ui::app_state::MessageKind::Info)
    );
    rt.click("dialog-message-ok");
    frame(&mut rt);
    assert!(rt.state.message.is_none());
}

#[test]
fn reveal_folder_and_tag_picker_search_expansion_work() {
    let mut fx = Fixture::new("定位标签库");
    let nested_id = fx.add_file("旅行/2024/a.jpg", MediaKind::Image, b"a");
    let other_id = fx.add_file("其他/b.jpg", MediaKind::Image, b"b");
    let group = fx.store.create_tag_group("场景").unwrap();
    let seaside = fx.store.create_tag("海边", Some(group.id)).unwrap();
    let mountain = fx.store.create_tag("山顶", Some(group.id)).unwrap();
    let loose = fx.store.create_tag("待整理", None).unwrap();

    let mut rt = runtime_with(fx.state());
    rt.click(&format!("card-{nested_id}"));
    frame(&mut rt);
    assert_eq!(rt.state.browse.selection.primary, Some(nested_id));
    assert!(rt.find("reveal-folder-button").is_some());

    // Reveal in folder tree: selects the nested folder, filters to it and keeps media selected.
    rt.click("reveal-folder-button");
    wait_until(&mut rt, "revealed folder", |s| {
        s.folder_tree.selected == FolderKey::library("旅行\\2024")
            && !s.browse.is_loading
            && s.browse.items.len() == 1
            && s.browse.items[0].record.id == nested_id
    });
    rt.frame(0.0);
    assert!(rt.state.status_text().contains("已定位到文件夹"));
    assert!(
        rt.find(&folder_node_key(&FolderKey::library("旅行\\2024")))
            .is_some()
    );

    // Back to all media and open the tag picker.
    rt.click("folder-node-root");
    wait_until(&mut rt, "all media again", |s| s.browse.items.len() == 2);
    rt.update(|s, _| s.select_single(other_id));
    frame(&mut rt);
    rt.click("add-tags-button");
    frame(&mut rt);
    assert!(rt.find("dialog-tag-picker").is_some());
    assert!(
        rt.find(&format!("tag-picker-item-{}", seaside.id))
            .is_some()
    );
    assert!(
        rt.find(&format!("tag-picker-item-{}", mountain.id))
            .is_some()
    );
    assert!(rt.find(&format!("tag-picker-item-{}", loose.id)).is_some());

    // Typing into the search box filters tags and expands matching groups.
    rt.click("tag-picker-search");
    frame(&mut rt);
    rt.key(KeyEvent::from(Key::Text("山".to_string())));
    rt.frame(DT);
    assert!(
        rt.find(&format!("tag-picker-item-{}", mountain.id))
            .is_some()
    );
    assert!(
        rt.find(&format!("tag-picker-item-{}", seaside.id))
            .is_none()
    );
    assert!(rt.find(&format!("tag-picker-item-{}", loose.id)).is_none());
    assert!(
        rt.find(&format!("tag-picker-section-{}", group.id))
            .is_some()
    );

    // No-match search shows the empty hint.
    rt.key(KeyEvent::from(Key::Text("不存在".to_string())));
    rt.frame(DT);
    assert!(rt.find("tag-picker-empty").is_some());
    assert!(
        rt.find(&format!("tag-picker-item-{}", mountain.id))
            .is_none()
    );

    rt.click("dialog-cancel");
    frame(&mut rt);
    assert!(rt.find("dialog-tag-picker").is_none());
}

#[test]
fn import_new_folder_move_rename_and_remove_flow() {
    let fx = Fixture::new("整理库");
    let source_dir = fx._temp.path().join("sources");
    fs::create_dir_all(&source_dir).unwrap();
    fs::write(source_dir.join("x.jpg"), b"xx").unwrap();
    fs::write(source_dir.join("y.png"), b"yyy").unwrap();

    let mut rt = runtime_with(fx.state());
    rt.update(|s, _| {
        s.open_import_dialog(vec![source_dir.to_string_lossy().into_owned()]);
    });
    wait_until(&mut rt, "import candidates", |s| {
        s.dialog.as_ref().is_some_and(|d| {
            matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if i.candidate_count == 2 && !i.is_enumerating)
        })
    });
    rt.frame(0.0);
    assert!(rt.find("dialog-import").is_some());
    assert!(
        elem_text(&rt, "import-candidate-text")
            .unwrap_or_default()
            .contains("2")
    );
    rt.click("import-mode-copy");
    frame(&mut rt);
    assert!(rt.state
        .dialog
        .as_ref()
        .is_some_and(|d| matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if i.mode == frameshelf_core::models::ImportMode::Copy)));
    rt.click("import-start");
    wait_until(&mut rt, "import finished", |s| {
        s.dialog.as_ref().is_some_and(|d| {
            matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if !i.is_running && i.summary_text.contains("已复制 2 项"))
        }) && s.browse.items.len() == 2
    });
    rt.frame(0.0);
    assert!(rt.find("import-summary").is_some());
    rt.click("import-close");
    frame(&mut rt);
    assert!(rt.find("dialog-import").is_none());
    assert!(fx.root.join("sources").join("x.jpg").is_file());
    assert!(fx.root.join("sources").join("y.png").is_file());

    // New folder via text prompt dialog.
    rt.click("folder-new");
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_some());
    rt.key(KeyEvent::from(Key::Text("新文件夹".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "folder created", |s| {
        s.folder_tree
            .roots
            .first()
            .is_some_and(|root| root.children.iter().any(|n| n.label == "新文件夹"))
    });
    assert!(fx.root.join("新文件夹").is_dir());

    // Move first item into the new folder.
    let x_id = *fx.ids.get("x.jpg").unwrap_or(&0);
    let x_id = if x_id != 0 {
        x_id
    } else {
        rt.state
            .browse
            .items
            .iter()
            .find(|i| i.record.file_name == "x.jpg")
            .unwrap()
            .record
            .id
    };
    rt.update(|s, _| {
        s.clear_selection();
        s.select_single(x_id);
        s.open_move_to_dialog();
    });
    frame(&mut rt);
    assert!(rt.find("dialog-move-to").is_some());
    rt.update(|s, _| s.move_to_select(FolderKey::library("新文件夹")));
    rt.frame(0.0);
    rt.click("dialog-ok");
    wait_until(&mut rt, "moved", |s| {
        s.progress.operation.is_none()
            && s.item_by_id(x_id)
                .is_some_and(|i| i.record.folder == "新文件夹")
    });
    assert!(fx.root.join("新文件夹").join("x.jpg").is_file());

    // Cross-check library contents on disk after import/move.
    assert!(fx.root.join("sources").join("y.png").is_file());
    assert!(fx.root.join("新文件夹").join("x.jpg").is_file());
}

#[test]
fn rename_dialog_and_remove_confirmation_work() {
    let mut fx = Fixture::new("重命名库");
    let a_id = fx.add_file("a.jpg", MediaKind::Image, b"a");
    let mut rt = runtime_with(fx.state());
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    rt.click("toolbar-rename");
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_some());
    assert!(rt.find("dialog-text-prompt-input").is_some());
    key(&mut rt, Key::Escape);
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_none());

    // Open again and confirm through the popup dialog.
    rt.click("toolbar-rename");
    frame(&mut rt);
    rt.update(|s, _| {
        if let Some(frameshelf_ui::app_state::DialogState::TextPrompt(prompt)) = s.dialog.as_mut() {
            prompt.edit = TextEdit::new("renamed");
        }
    });
    rt.frame(0.0);
    rt.click("dialog-ok");
    wait_until(&mut rt, "renamed", |s| {
        s.dialog.is_none()
            && s.browse
                .items
                .iter()
                .any(|i| i.record.file_name == "renamed.jpg")
    });
    assert!(fx.root.join("renamed.jpg").is_file());

    // Delete triggers confirmation and goes through the recycle bin.
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    rt.click("toolbar-remove");
    frame(&mut rt);
    assert!(rt.find("dialog-message").is_some());
    rt.click("dialog-message-ok");
    wait_until(&mut rt, "removed", |s| {
        s.progress.operation.is_none() && s.browse.items.is_empty()
    });
    assert!(!fx.root.join("renamed.jpg").exists());
}

#[test]
fn batch_rename_display_order_random_sort_and_focus_ownership_work() {
    let mut fx = Fixture::new("批量重命名库");
    fx.add_file("a.jpg", MediaKind::Image, b"aaa");
    fx.add_file("b.jpg", MediaKind::Image, b"bbb");
    fx.add_file("c.jpg", MediaKind::Image, b"ccc");
    let clip_id = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let mut rt = runtime_with(fx.state());
    wait_until(&mut rt, "all media", |s| s.browse.items.len() == 4);

    // Display order: a.jpg, b.jpg, c.jpg, clip.mp4. Ctrl+A then F2 opens batch rename.
    rt.update(|_, tx| tx.focus("pane-center", true));
    rt.frame(0.0);
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert_eq!(rt.state.browse.selection.selected_count(), 4);
    key(&mut rt, Key::Function(2));
    assert!(rt.find("dialog-text-prompt").is_some());
    assert!(rt.find("dialog-text-prompt-input").is_some());
    rt.key(KeyEvent::from(Key::Text("合集".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "batch renamed", |s| {
        s.dialog.is_none()
            && s.browse
                .items
                .iter()
                .any(|item| item.record.file_name == "合集 (1).jpg")
    });
    // 按显示顺序依次编号，并保留各文件内容与扩展名。
    assert_eq!(fs::read(fx.root.join("合集 (1).jpg")).unwrap(), b"aaa");
    assert_eq!(fs::read(fx.root.join("合集 (2).jpg")).unwrap(), b"bbb");
    assert_eq!(fs::read(fx.root.join("合集 (3).jpg")).unwrap(), b"ccc");
    assert!(fx.root.join("合集 (4).mp4").is_file());
    assert!(!fx.root.join("a.jpg").exists());

    // 随机排序：排序弹出框中选择随机（升序/降序不生效），再次选择会切换种子。
    rt.click("browse-sort");
    frame(&mut rt);
    assert!(rt.find("sort-popup").is_some());
    rt.click("sort-field-random");
    wait_until(&mut rt, "random sort", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Random
            && s.browse.items.len() == 4
    });
    rt.frame(0.0);
    let first_seed = rt.state.browse.random_seed;
    assert!(rt.find("browse-shuffle").is_none());
    // 随机排序时方向选择被禁用，点击不会改变排序状态。
    rt.click("sort-direction-desc");
    frame(&mut rt);
    assert!(!rt.state.browse.sort_descending);
    assert_eq!(rt.state.browse.random_seed, first_seed);
    rt.click("sort-field-random");
    wait_until(&mut rt, "reshuffle random", |s| {
        s.browse.random_seed != first_seed && !s.browse.is_loading
    });
    assert_ne!(rt.state.browse.random_seed, first_seed);
    assert_eq!(
        rt.state.browse.sort_field,
        frameshelf_core::models::MediaSortField::Random
    );
    rt.frame(0.0);
    key(&mut rt, Key::Escape);
    assert!(rt.find("sort-popup").is_none());

    // 预览控件获得焦点时不应被预览快捷键抢走方向键。
    rt.update(|s, _| s.select_single(clip_id));
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip_id)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    rt.click("play-toggle");
    frame(&mut rt);
    assert!(rt.state.preview.show_video);
    rt.state.seek_preview_to(0);
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("seek-slider", true));
    rt.frame(0.0);
    key(&mut rt, Key::Right);
    // 滑块获得焦点时方向键按滑块步长调整，不触发预览 5 秒快进。
    assert_eq!(rt.state.preview.position_ms, 500);
    rt.update(|_, tx| tx.focus("speed-combo", true));
    rt.frame(0.0);
    let rate_before = rt.state.preview.playback_rate;
    key(&mut rt, Key::Text("[".to_string()));
    assert_eq!(rt.state.preview.playback_rate, rate_before);
    rt.update(|_, tx| tx.focus("pane-preview", true));
    rt.frame(0.0);
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.preview.position_ms, 1_200);
}

#[test]
fn drag_drop_opens_import_dialog_on_next_turn_and_filters_paths() {
    let fx = Fixture::new("拖放库");
    let drop_dir = fx._temp.path().join("drop");
    fs::create_dir_all(&drop_dir).unwrap();
    let png = drop_dir.join("ok.png");
    let txt = drop_dir.join("notes.txt");
    fs::write(&png, b"png").unwrap();
    fs::write(&txt, b"txt").unwrap();

    let mut rt = runtime_with(fx.state());
    let (x, y) = rt.find("drop-zone").expect("drop zone");
    rt.drag_files(vec![png.clone(), txt.clone()], Some((x, y)));
    rt.frame(DT);
    assert!(rt.state.browse.drop_over);
    assert!(rt.find("drop-overlay").is_some());
    rt.drop_files(vec![png.clone(), txt.clone()], Some((x, y)));
    rt.frame(DT);
    // Deferred: import dialog opens on a later tick.
    wait_until(&mut rt, "deferred import dialog", |s| {
        matches!(
            s.dialog,
            Some(frameshelf_ui::app_state::DialogState::Import(_))
        )
    });
    let source_ok = rt.state.dialog.as_ref().is_some_and(|d| {
        matches!(d, frameshelf_ui::app_state::DialogState::Import(i) if i.sources.len() == 1 && i.sources[0].ends_with("ok.png"))
    });
    assert!(source_ok);
    assert!(rt.find("dialog-import").is_some());

    // Rejected hover overlay for unsupported content.
    rt.update(|s, _| s.close_import_dialog());
    frame(&mut rt);
    rt.drag_files(vec![txt.clone()], Some((x, y)));
    rt.frame(DT);
    assert!(rt.state.browse.drop_rejected || !rt.state.accepts_drop(std::slice::from_ref(&txt)));
}

#[test]
fn duplicate_window_grouping_manual_merge_keep_and_close() {
    let mut fx = Fixture::new("查重库");
    let a_id = fx.add_file("视频/dupA.mp4", MediaKind::Video, b"a");
    let b_id = fx.add_file("视频/dupB.mp4", MediaKind::Video, b"b");
    let other_id = fx.add_file("视频/other.mp4", MediaKind::Video, b"c");
    let mut state = fx.state();
    state.settings.duplicate_tolerance_ms = 1000;
    let mut rt = runtime_with(state);

    rt.update(|s, _| s.select_folder(FolderKey::library("视频")));
    wait_until(&mut rt, "video folder items", |s| s.browse.items.len() == 3);
    rt.click("toolbar-duplicates");
    frame(&mut rt);
    assert_eq!(rt.shared_window_keys(), vec!["duplicates"]);
    wait_until(&mut rt, "duplicate scan", |s| {
        s.duplicate
            .as_ref()
            .is_some_and(|d| !d.is_scanning && d.result.is_some())
    });
    let group_info = {
        let dup = rt.state.duplicate.as_ref().unwrap();
        (
            dup.groups.len(),
            dup.groups[0].group.items.len(),
            dup.groups[0]
                .group
                .items
                .iter()
                .map(|i| i.record.id)
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(group_info.0, 1, "one duration group");
    assert_eq!(group_info.1, 2, "two grouped videos");
    assert!(group_info.2.contains(&a_id) && group_info.2.contains(&b_id));
    assert!(!group_info.2.contains(&other_id));

    // Shared window renders rows and toggles row selection/preview.
    let (has_row, has_picture_tolerance, title) = rt
        .with_window("duplicates", |w| {
            w.frame(0.0);
            (
                w.find(&format!("dup-row-{a_id}")).is_some(),
                w.find("dup-picture-tolerance-combo").is_some(),
                w.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("dup-title"))
                    .and_then(|e| e.text)
                    .unwrap_or_default(),
            )
        })
        .unwrap();
    assert!(has_row);
    assert!(has_picture_tolerance);
    assert!(title.contains("视频"));

    rt.with_window("duplicates", |w| {
        w.click(&format!("dup-row-{a_id}"));
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    assert_eq!(
        rt.state.duplicate.as_ref().and_then(|d| d.current_item),
        Some(a_id)
    );

    // Check/uncheck defaults: suggested keep not checked, other duplicate checked.
    let dup = rt.state.duplicate.as_ref().unwrap();
    let group = &dup.groups[0].group;
    let keep_id = group
        .items
        .iter()
        .find(|i| i.is_suggested_keep)
        .unwrap()
        .record
        .id;
    let other_dup_id = if keep_id == a_id { b_id } else { a_id };
    assert!(!dup.checked_for(
        group,
        group.items.iter().find(|i| i.record.id == keep_id).unwrap()
    ));
    assert!(
        dup.checked_for(
            group,
            group
                .items
                .iter()
                .find(|i| i.record.id == other_dup_id)
                .unwrap()
        )
    );

    // Flip checkbox through the UI.
    rt.with_window("duplicates", |w| {
        w.click(&format!("dup-check-{other_dup_id}"));
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    assert_eq!(
        rt.state.duplicate.as_ref().unwrap().checked_ids(),
        Vec::<i64>::new()
    );

    // Manual group: select both rows (Ctrl-like state call) and click merge.
    rt.update(|s, _| {
        let dup = s.duplicate.as_mut().unwrap();
        dup.selected_ids.clear();
        dup.selected_ids.insert(a_id);
        dup.selected_ids.insert(b_id);
    });
    rt.with_window("duplicates", |w| {
        w.frame(0.0);
        w.click("dup-merge");
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    let dup = rt.state.duplicate.as_ref().unwrap();
    assert_eq!(dup.groups.len(), 1);
    assert_eq!(
        dup.groups[0].group.visual_kind,
        DuplicateGroupVisualKind::Manual
    );
    assert!(dup.manual.group_for(a_id).is_some());

    // Set current b as keep and verify keep switches.
    rt.update(|s, _| {
        if let Some(dup) = s.duplicate.as_mut() {
            dup.current_item = Some(b_id);
            dup.selected_ids.clear();
            dup.selected_ids.insert(b_id);
        }
    });
    rt.with_window("duplicates", |w| {
        w.frame(0.0);
        w.click("dup-set-keep");
        w.frame(DT);
    })
    .unwrap();
    rt.frame(DT);
    let dup = rt.state.duplicate.as_ref().unwrap();
    let keep = dup.groups[0]
        .group
        .items
        .iter()
        .find(|i| i.is_suggested_keep)
        .unwrap()
        .record
        .id;
    assert_eq!(keep, b_id);
    assert!(
        dup.checked_for(
            &dup.groups[0].group,
            dup.groups[0]
                .group
                .items
                .iter()
                .find(|i| i.record.id == a_id)
                .unwrap()
        )
    );
    assert!(
        !dup.checked_for(
            &dup.groups[0].group,
            dup.groups[0]
                .group
                .items
                .iter()
                .find(|i| i.record.id == b_id)
                .unwrap()
        )
    );

    // Changing tolerance regroups from cached candidates without rescanning.
    let scans_before = rt.state.duplicate_counters.scans_started;
    rt.update(|s, _| s.duplicate_change_tolerance(0));
    rt.frame(DT);
    assert_eq!(rt.state.duplicate_counters.scans_started, scans_before);
    assert_eq!(rt.state.settings.duplicate_tolerance_ms, 0);
    assert_eq!(rt.state.duplicate.as_ref().unwrap().manual.len(), 1);

    // Changing picture similarity tolerance also regroups from cached hashes only.
    rt.update(|s, _| s.duplicate_change_picture_tolerance(95));
    rt.frame(DT);
    assert_eq!(rt.state.duplicate_counters.scans_started, scans_before);
    assert_eq!(rt.state.settings.duplicate_picture_tolerance_percent, 95);
    let dup = rt.state.duplicate.as_ref().unwrap();
    assert_eq!(dup.picture_tolerance_percent, 95);
    assert_eq!(dup.result.as_ref().unwrap().picture_tolerance_percent, 95);
    assert_eq!(dup.manual.len(), 1);

    // Close window: state and shared window both cleared.
    assert!(rt.request_close_window("duplicates"));
    frame(&mut rt);
    assert!(rt.shared_window_keys().is_empty());
    assert!(rt.state.duplicate.is_none());
}

#[test]
fn duplicate_thumbnails_are_isolated_from_main_cache_and_retried() {
    let mut fx = Fixture::new("查重封面");
    let a_id = fx.add_file("视频/dup-a.mp4", MediaKind::Video, b"a");
    let b_id = fx.add_file("视频/dup-b.mp4", MediaKind::Video, b"b");
    let mut state = fx.state();

    // Fill the main window's LRU cache to capacity.
    for id in 10_000..(10_000 + frameshelf_ui::thumbs::LRU_CAP as i64) {
        state
            .thumbs
            .insert_synthetic(id, 1, 1, vec![255, 255, 255, 255]);
    }
    assert_eq!(state.thumbs.len(), frameshelf_ui::thumbs::LRU_CAP);

    let result = DuplicateScanResult {
        tolerance_ms: 1000,
        candidates: vec![
            DuplicateCandidate {
                record: state.item_by_id(a_id).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: true,
            },
            DuplicateCandidate {
                record: state.item_by_id(b_id).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: false,
            },
        ],
        ..Default::default()
    };
    let mut dup =
        frameshelf_ui::app_state::DuplicateWindowState::new("视频".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    state.duplicate = Some(dup);
    state.apply_duplicate_result(result);

    // Main grid visibility refresh must not cancel duplicate-window requests.
    state.browse.items.clear();
    state.on_visible_rows(0..0);

    let mut rt = runtime_with(state);
    wait_until(&mut rt, "duplicate thumbnails", |s| {
        s.duplicate
            .as_ref()
            .is_some_and(|d| d.thumbs.get(a_id).is_some() && d.thumbs.get(b_id).is_some())
    });
    // The main window's previously displayed covers were not evicted.
    assert_eq!(rt.state.thumbs.len(), frameshelf_ui::thumbs::LRU_CAP);
    assert!(rt.state.thumbs.get(10_000).is_some());

    // If a duplicate-window cover goes missing, polling retries it.
    rt.update(|s, _| {
        s.duplicate.as_mut().unwrap().thumbs.invalidate(a_id);
    });
    wait_until(&mut rt, "duplicate thumbnail retried", |s| {
        s.duplicate
            .as_ref()
            .is_some_and(|d| d.thumbs.get(a_id).is_some())
    });
    assert_eq!(rt.state.thumbs.len(), frameshelf_ui::thumbs::LRU_CAP);
}

#[test]
fn apply_duplicate_result_builds_visual_groups_and_unmerge() {
    let mut fx = Fixture::new("画面查重");
    let a_id = fx.add_file("视频/one.mp4", MediaKind::Video, b"1");
    let b_id = fx.add_file("视频/two.mp4", MediaKind::Video, b"2");
    let c_id = fx.add_file("视频/three.mp4", MediaKind::Video, b"3");
    let mut state = fx.state();
    let result = DuplicateScanResult {
        groups: vec![],
        candidates: vec![
            DuplicateCandidate {
                record: MediaRecord {
                    id: a_id,
                    location_kind: MediaLocationKind::Library,
                    stored_path: "视频\\one.mp4".to_string(),
                    folder: "视频".to_string(),
                    file_name: "one.mp4".to_string(),
                    kind: MediaKind::Video,
                    size_bytes: 300,
                    last_write_time: TS.to_string(),
                    imported_at: TS.to_string(),
                    rating: 0,
                },
                duration_ms: 5000,
                width: Some(1920),
                height: Some(1080),
                visual_hash: Some(0xFFFF_FFFF_FFFF_FFFF),
                is_suggested_keep: false,
            },
            DuplicateCandidate {
                record: MediaRecord {
                    id: b_id,
                    location_kind: MediaLocationKind::Library,
                    stored_path: "视频\\two.mp4".to_string(),
                    folder: "视频".to_string(),
                    file_name: "two.mp4".to_string(),
                    kind: MediaKind::Video,
                    size_bytes: 200,
                    last_write_time: TS.to_string(),
                    imported_at: TS.to_string(),
                    rating: 0,
                },
                duration_ms: 5100,
                width: Some(1920),
                height: Some(1080),
                visual_hash: Some(0xFFFF_FFFF_FFFF_FFFF),
                is_suggested_keep: false,
            },
            DuplicateCandidate {
                record: MediaRecord {
                    id: c_id,
                    location_kind: MediaLocationKind::Library,
                    stored_path: "视频\\three.mp4".to_string(),
                    folder: "视频".to_string(),
                    file_name: "three.mp4".to_string(),
                    kind: MediaKind::Video,
                    size_bytes: 100,
                    last_write_time: TS.to_string(),
                    imported_at: TS.to_string(),
                    rating: 0,
                },
                duration_ms: 5200,
                width: Some(1920),
                height: Some(1080),
                visual_hash: Some(0),
                is_suggested_keep: false,
            },
        ],
        video_count: 3,
        compared_count: 3,
        unreadable_count: 0,
        missing_count: 0,
        fingerprinted_count: 3,
        fingerprint_missing_count: 0,
        compared_thumbnails: true,
        tolerance_ms: 1000,
        picture_tolerance_percent: 90,
        include_subfolders: false,
    };
    state.select_folder(FolderKey::library("视频"));
    // Install duplicate state without opening the shared window.
    let mut dup =
        frameshelf_ui::app_state::DuplicateWindowState::new("视频".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    dup.apply_result(result, 1000, true);
    state.duplicate = Some(dup);
    // Same-picture cluster: one keep + one removable; different picture is alone.
    let dup = state.duplicate.as_ref().unwrap();
    assert_eq!(dup.groups.len(), 2);
    let same = dup
        .groups
        .iter()
        .find(|g| g.group.visual_kind == DuplicateGroupVisualKind::SamePicture)
        .expect("same picture group");
    assert_eq!(same.group.items.len(), 2);
    let keep = same
        .group
        .items
        .iter()
        .find(|i| i.is_suggested_keep)
        .unwrap();
    assert_eq!(keep.record.id, a_id);
    let alone = dup
        .groups
        .iter()
        .find(|g| g.group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .expect("single picture group");
    assert_eq!(alone.group.items[0].record.id, c_id);
    assert!(!dup.checked_for(&alone.group, &alone.group.items[0]));
    assert_eq!(dup.checked_ids(), vec![b_id]);
}

#[test]
fn duplicate_picture_tolerance_regroups_cached_hashes_without_rescan() {
    let mut fx = Fixture::new("画面容差");
    let a_id = fx.add_file("视频/near-a.mp4", MediaKind::Video, b"1");
    let b_id = fx.add_file("视频/near-b.mp4", MediaKind::Video, b"2");
    let mut state = fx.state();
    state.settings.duplicate_picture_tolerance_percent = 90;

    let make_candidate = |id, file_name: &str, hash: u64| DuplicateCandidate {
        record: MediaRecord {
            id,
            location_kind: MediaLocationKind::Library,
            stored_path: format!("视频\\{file_name}"),
            folder: "视频".to_string(),
            file_name: file_name.to_string(),
            kind: MediaKind::Video,
            size_bytes: 100,
            last_write_time: TS.to_string(),
            imported_at: TS.to_string(),
            rating: 0,
        },
        duration_ms: 5000,
        width: Some(1920),
        height: Some(1080),
        visual_hash: Some(hash),
        is_suggested_keep: false,
    };

    // 两个指纹相差 6 位（相似度 91%）：90% 下成组，95% / 100% 下分开。
    let result = DuplicateScanResult {
        candidates: vec![
            make_candidate(a_id, "near-a.mp4", 0),
            make_candidate(b_id, "near-b.mp4", 0x3F),
        ],
        video_count: 2,
        compared_count: 2,
        fingerprinted_count: 2,
        compared_thumbnails: true,
        tolerance_ms: 1000,
        picture_tolerance_percent: 90,
        ..Default::default()
    };
    let mut dup =
        frameshelf_ui::app_state::DuplicateWindowState::new("视频".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    dup.apply_result(result, 1000, true);
    state.duplicate = Some(dup);
    {
        let dup = state.duplicate.as_ref().unwrap();
        assert_eq!(dup.groups.len(), 1);
        assert_eq!(
            dup.groups[0].group.visual_kind,
            DuplicateGroupVisualKind::SamePicture
        );
        assert_eq!(dup.checked_ids(), vec![b_id]);
    }

    let scans_before = state.duplicate_counters.scans_started;
    state.duplicate_change_picture_tolerance(95);
    assert_eq!(state.duplicate_counters.scans_started, scans_before);
    assert_eq!(state.settings.duplicate_picture_tolerance_percent, 95);
    let dup = state.duplicate.as_ref().unwrap();
    assert_eq!(dup.groups.len(), 2);
    assert!(
        dup.groups
            .iter()
            .all(|group| group.group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
    );
    assert!(dup.checked_ids().is_empty());

    state.duplicate_change_picture_tolerance(100);
    assert_eq!(state.duplicate_counters.scans_started, scans_before);
    assert_eq!(state.settings.duplicate_picture_tolerance_percent, 100);
    // 非法百分比吸附到有效选项。
    state.duplicate_change_picture_tolerance(97);
    assert_eq!(state.settings.duplicate_picture_tolerance_percent, 95);
}

#[test]
fn settings_and_folders_order_persist_and_recent_libraries_update() {
    let mut fx = Fixture::new("设置库");
    fx.add_file("B/x.jpg", MediaKind::Image, b"b");
    fx.add_file("A/y.jpg", MediaKind::Image, b"a");
    let settings_path = fx._temp.path().join("settings.json");
    let settings_service = Arc::new(AppSettingsService::new(&settings_path).unwrap());
    let mut state = fx.state();
    state.app_services = AppServices {
        settings_store: Some(settings_service.clone()),
        name_comparer: Arc::new(PortableNaturalComparer),
        factory: state.app_services.factory.clone(),
        playback_backend: None,
        window_activator: None,
        shell_actions: None,
        update_backend: None,
    };
    // Sort top-level folders manually and pin B to top.
    state.pin_folder_to_top(&FolderKey::library("B"));
    state.persist_settings();
    assert_eq!(
        state.folder_tree.sort_mode,
        frameshelf_core::models::FolderSortMode::Manual
    );
    assert_eq!(
        state.folder_tree.manual_order.first().map(String::as_str),
        Some("B")
    );
    let mut rt = runtime_with(state);
    // Wait for recent library and folder order writes.
    wait_until(&mut rt, "settings saved", |_| {
        !settings_service.load().recent_libraries.is_empty()
    });
    let saved = settings_service.load();
    assert_eq!(saved.recent_libraries[0].name, "设置库");
    // Folder order saved in the library database.
    wait_until(&mut rt, "folder order saved", |_| {
        fx.store.get_folder_order().unwrap().mode == frameshelf_core::models::FolderSortMode::Manual
    });
    let order = fx.store.get_folder_order().unwrap();
    assert_eq!(order.mode, frameshelf_core::models::FolderSortMode::Manual);
    assert_eq!(order.folders.first().map(String::as_str), Some("B"));
}

#[test]
fn new_library_dialog_creates_and_opens_library_and_reports_open_failure() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("NewLibrary");
    fs::create_dir_all(&folder).unwrap();
    let mut rt = runtime_with(AppState::default());
    rt.click("toolbar-new-library");
    frame(&mut rt);
    rt.update(|s, _| s.set_new_library_folder(folder.to_string_lossy().into_owned()));
    rt.frame(0.0);
    assert!(rt.find("dialog-new-library").is_some());
    rt.click("dialog-ok");
    wait_until(&mut rt, "new library opened", |s| s.has_library());
    assert!(folder.join(".frameshelf").join("library.json").is_file());
    assert_eq!(rt.state.library.display_name, "NewLibrary");
    assert!(rt.state.dialog.is_none());
    assert_eq!(elem_text(&rt, "app-title").as_deref(), Some("NewLibrary"));
    assert_eq!(rt.window_title(), Some("FrameShelf"));

    // Opening a plain folder (not a library) fails gracefully with an error.
    let plain = temp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    let baseline_generation = rt.state.library.generation;
    rt.update(|s, _| s.open_library_async(plain.to_string_lossy().into_owned(), None));
    wait_until(&mut rt, "open failure message", |s| {
        s.library.generation > baseline_generation && !s.is_busy() && s.message.is_some()
    });
    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| { m.kind == frameshelf_ui::app_state::MessageKind::Error })
    );
    // Error message closes on confirm; library stays open.
    rt.click("dialog-message-ok");
    frame(&mut rt);
    assert!(rt.state.message.is_none());
    assert!(rt.state.has_library());
}

#[test]
fn corrupt_legacy_library_requires_confirmation_before_recreating() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("BrokenLegacy");
    let data_dir = folder.join(".frameshelf");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("library.json"), "{ broken").unwrap();

    let mut rt = runtime_with(AppState::default());
    rt.update(|s, _| s.open_library_async(folder.to_string_lossy().into_owned(), None));
    wait_until(&mut rt, "corruption reported", |s| s.message.is_some());

    // 未经确认：磁盘数据原样保留，资源库没有打开。
    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| m.kind == frameshelf_ui::app_state::MessageKind::Confirm)
    );
    assert!(!rt.state.has_library());
    assert_eq!(
        fs::read_to_string(data_dir.join("library.json")).unwrap(),
        "{ broken"
    );
    let discarded = || -> Vec<PathBuf> {
        fs::read_dir(&folder)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with(".frameshelf.discarded-"))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(discarded().is_empty());

    rt.click("dialog-message-ok");
    wait_until(&mut rt, "library recreated after confirmation", |s| {
        s.has_library() && s.message.is_some()
    });

    assert!(
        rt.state
            .message
            .as_ref()
            .is_some_and(|m| m.kind == frameshelf_ui::app_state::MessageKind::Info)
    );
    let message = rt.state.message.as_ref().unwrap().message.clone();
    assert!(
        message.contains(".frameshelf.discarded-"),
        "message={message}"
    );
    assert_eq!(rt.state.library.display_name, "BrokenLegacy");
    assert!(folder.join(".frameshelf").join("library.json").is_file());
    // 旧数据保留为带时间戳的备份，没有被删除。
    let backups = discarded();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(
        fs::read_to_string(backups[0].join("library.json")).unwrap(),
        "{ broken"
    );
    assert!(!rt.state.is_busy());

    rt.click("dialog-message-ok");
    frame(&mut rt);
    assert!(rt.state.message.is_none());
}

#[test]
fn video_preview_state_machine_speed_volume_and_markers() {
    let mut fx = Fixture::new("预览库");
    let clip_id = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let mut rt = runtime_with(fx.state());
    rt.click(&format!("card-{clip_id}"));
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip_id)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    rt.frame(0.0);
    assert_eq!(rt.state.preview.media_id, Some(clip_id));
    assert!(!rt.state.preview.show_video, "cover only before play");
    assert!(rt.find("preview-cover").is_some());
    assert!(rt.find("preview-native-view").is_none());

    // Play -> paused -> stop transitions and playback lease ownership.
    rt.click("play-toggle");
    frame(&mut rt);
    assert!(rt.state.preview.show_video);
    assert!(rt.state.preview.is_playing);
    assert!(rt.state.preview.playback_lease.is_some());
    assert!(rt.find("preview-native-view").is_some());
    rt.click("play-toggle");
    frame(&mut rt);
    assert!(!rt.state.preview.is_playing);
    assert!(rt.state.preview.show_video);
    assert!(
        rt.state.preview.playback_lease.is_some(),
        "pause keeps the playback lease"
    );
    rt.click("stop-button");
    frame(&mut rt);
    assert!(!rt.state.preview.show_video);
    assert!(rt.state.preview.playback_lease.is_none());
    assert!(rt.find("preview-cover").is_some());

    // Dragging the progress slider while stopped is ignored.
    let stopped_seek_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("seek-slider"))
        .map(|e| e.rect)
        .expect("seek slider while stopped");
    let stopped_seek_y = stopped_seek_rect[1] + stopped_seek_rect[3] * 0.5;
    rt.pointer_down(
        stopped_seek_rect[0] + stopped_seek_rect[2] * 0.2,
        stopped_seek_y,
    );
    rt.frame(DT);
    rt.pointer_move(
        stopped_seek_rect[0] + stopped_seek_rect[2] * 0.6,
        stopped_seek_y,
    );
    rt.frame(DT);
    rt.pointer_up(
        stopped_seek_rect[0] + stopped_seek_rect[2] * 0.6,
        stopped_seek_y,
    );
    rt.frame(DT);
    assert!(!rt.state.preview.is_seeking);
    assert_eq!(rt.state.preview.position_ms, 0);

    // Start again and test keyboard shortcuts on the focused preview pane.
    rt.click("play-toggle");
    frame(&mut rt);
    rt.update(|_, tx| tx.focus("pane-preview", true));
    rt.frame(0.0);
    rt.state.seek_preview_to(3_000);
    rt.frame(0.0);
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview.position_ms, 0);
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.preview.position_ms, 5_000);
    let volume = rt.state.preview.volume;
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview.volume, volume + 5);
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.preview.volume, volume);

    // Drag the seek slider: visual position follows the pointer and commits on release.
    let seek_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("seek-slider"))
        .map(|e| e.rect)
        .expect("seek slider");
    let seek_y = seek_rect[1] + seek_rect[3] * 0.5;
    rt.pointer_down(seek_rect[0] + seek_rect[2] * 0.2, seek_y);
    rt.frame(DT);
    rt.pointer_move(seek_rect[0] + seek_rect[2] * 0.6, seek_y);
    rt.frame(DT);
    assert!(
        (rt.state.preview.position_ms - 3_000).abs() <= 100,
        "dragging seek slider position={}",
        rt.state.preview.position_ms
    );
    rt.pointer_up(seek_rect[0] + seek_rect[2] * 0.6, seek_y);
    rt.frame(DT);
    assert!((rt.state.preview.position_ms - 3_000).abs() <= 100);
    // Dragging a slider must not leave focus on it, otherwise arrow keys step
    // the slider instead of using the preview shortcuts (volume up/down).
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview.position_ms, 0);
    let volume = rt.state.preview.volume;
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview.volume, volume + 5);
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.preview.volume, volume);

    // Drag the volume slider horizontally.
    let volume_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("volume-slider"))
        .map(|e| e.rect)
        .expect("volume slider");
    let volume_y = volume_rect[1] + volume_rect[3] * 0.5;
    rt.pointer_down(volume_rect[0] + volume_rect[2] * 0.25, volume_y);
    rt.frame(DT);
    rt.pointer_move(volume_rect[0] + volume_rect[2] * 0.5, volume_y);
    rt.frame(DT);
    assert_eq!(rt.state.preview.volume, 50);
    rt.pointer_up(volume_rect[0] + volume_rect[2] * 0.5, volume_y);
    rt.frame(DT);
    assert_eq!(rt.state.preview.volume, 50);
    rt.state.seek_preview_to(3_000);
    rt.frame(0.0);
    let volume = rt.state.preview.volume;
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview.position_ms, 0);
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview.volume, volume + 5);
    key(&mut rt, Key::Down);

    rt.state.seek_preview_to(2_000);
    rt.frame(0.0);

    // Speed combo popup changes rate, persists in settings, and [ / ] steps.
    rt.click("speed-combo");
    frame(&mut rt);
    rt.resolve_popup(Some("1.5")).unwrap();
    frame(&mut rt);
    assert!((rt.state.preview.playback_rate - 1.5).abs() < 1e-9);
    assert!((rt.state.settings.playback_rate - 1.5).abs() < 1e-9);
    rt.update(|_, tx| tx.focus("pane-preview", true));
    rt.frame(0.0);
    key(&mut rt, Key::Text("[".to_string()));
    assert!((rt.state.preview.playback_rate - 1.25).abs() < 1e-9);
    key(&mut rt, Key::Text("]".to_string()));
    assert!((rt.state.preview.playback_rate - 1.5).abs() < 1e-9);

    // Marker add/edit/jump/delete flow.
    rt.click("add-marker");
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_some());
    rt.key(KeyEvent::from(Key::Text("开场".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "marker added", |s| s.preview.markers.len() == 1);
    rt.frame(0.0);
    let marker_id = rt.state.preview.markers[0].id;
    assert_eq!(rt.state.preview.markers[0].position_ms, 2_000);
    assert_eq!(rt.state.preview.markers[0].note, "开场");
    assert!(rt.find(&format!("marker-{marker_id}")).is_some());
    assert!(rt.find(&format!("marker-dot-{marker_id}")).is_some());

    // Jump to marker clamps/positions playback.
    rt.state.seek_preview_to(0);
    rt.frame(0.0);
    rt.click(&format!("marker-{marker_id}"));
    frame(&mut rt);
    assert_eq!(rt.state.preview.position_ms, 2_000);

    // Edit marker note through the dialog.
    rt.click(&format!("edit-marker-{marker_id}"));
    frame(&mut rt);
    rt.update(|s, _| {
        if let Some(frameshelf_ui::app_state::DialogState::TextPrompt(prompt)) = s.dialog.as_mut() {
            prompt.edit = TextEdit::new("片头");
        }
    });
    rt.frame(0.0);
    rt.click("dialog-ok");
    wait_until(&mut rt, "marker edited", |s| {
        s.preview
            .markers
            .iter()
            .any(|m| m.id == marker_id && m.note == "片头")
    });

    // Delete marker.
    rt.click(&format!("delete-marker-{marker_id}"));
    wait_until(&mut rt, "marker deleted", |s| s.preview.markers.is_empty());
    assert!(
        rt.state
            .services()
            .unwrap()
            .backend
            .get_markers(clip_id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn detail_panel_scrolls_when_height_is_limited() {
    let mut fx = Fixture::new("详情滚动");
    let a_id = fx.add_file("a.jpg", MediaKind::Image, b"a");
    let group = fx.store.create_tag_group("场景").unwrap();
    let tag = fx.store.create_tag("海边", Some(group.id)).unwrap();
    fx.store.add_tag_to_media(&[a_id], tag.id).unwrap();
    let state = fx.state();
    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 420.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(state)
        .headless_runtime((1280.0, 420.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    wait_until(&mut rt, "tag chip", |s| {
        s.assigned_tags().iter().any(|(tag, _)| tag.name == "海边")
    });
    rt.frame(0.0);
    let scroll_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("detail-scroll"))
        .map(|e| e.rect)
        .expect("detail scroll viewport");
    assert_eq!(rt.scroll_offset_f64("detail-scroll"), Some((0.0, 0.0)));
    let x = scroll_rect[0] + scroll_rect[2] * 0.5;
    let y = scroll_rect[1] + scroll_rect[3] * 0.5;
    for _ in 0..10 {
        rt.wheel_event(
            rune::WheelEvent::new(0.0, -120.0)
                .at(x, y)
                .phase(rune::GesturePhase::Moved)
                .notch(true)
                .ticks(Some(-1.0)),
        );
        rt.frame(DT);
    }
    let (_, offset_y) = rt
        .scroll_offset_f64("detail-scroll")
        .expect("detail scroll offset");
    assert!(
        offset_y > 20.0,
        "detail panel should scroll when height is limited, offset_y={offset_y}"
    );
}

#[test]
fn cards_scale_to_fill_grid_based_on_columns_and_aspect_ratio() {
    let mut fx = Fixture::new("fill-card-size");
    let short_id = fx.add_file("short.jpg", MediaKind::Image, b"a");
    let long_name = format!("A{}.jpg", "x".repeat(120));
    let long_id = fx.add_file(&long_name, MediaKind::Image, b"bb");
    let mut rt = runtime_with(fx.state());
    frame(&mut rt);

    let metrics = rt.state.grid_metrics();
    let grid_width = rt.state.grid_available_width();
    let cols = rt.state.grid_columns() as f32;
    assert_eq!(cols as usize, rt.state.browse.items_per_row);
    assert!(
        (cols * metrics.card_width + frameshelf_ui::layout::GRID_GAP * (cols - 1.0) - grid_width)
            .abs()
            < 0.75,
        "cards and inter-column gaps must span the grid width"
    );
    let expected_w = metrics.card_width;
    let expected_h = (expected_w * frameshelf_ui::layout::CARD_THUMB_RATIO).round()
        + frameshelf_ui::layout::CARD_TEXT_H;
    assert!((metrics.card_height - expected_h).abs() < 0.01);

    let short = rt
        .presented(&format!("card-{short_id}"))
        .expect("short card")
        .0;
    let long = rt
        .presented(&format!("card-{long_id}"))
        .expect("long card")
        .0;
    assert!(
        (short[2] - expected_w).abs() < 0.5,
        "short card width {} != {expected_w}",
        short[2]
    );
    assert!(
        (long[2] - expected_w).abs() < 0.5,
        "long file name must not widen card: {} != {expected_w}",
        long[2]
    );
    assert!((short[2] - long[2]).abs() < 0.5);
    assert!(
        (short[3] - expected_h).abs() < 0.5,
        "card height {} != {expected_h}",
        short[3]
    );

    // Resizing the window keeps the column count and stretches cards to fill it.
    let narrow_w = expected_w;
    rt.set_viewport((1600.0, 900.0), 1.0);
    for _ in 0..8 {
        rt.frame(DT);
    }
    let expected_w = rt.state.grid_metrics().card_width;
    assert!(
        expected_w > narrow_w,
        "card width should grow with the wider window: {narrow_w} -> {expected_w}"
    );
    let short = rt
        .presented(&format!("card-{short_id}"))
        .expect("short card after resize")
        .0;
    assert!(
        (short[2] - expected_w).abs() < 0.5,
        "card width must fill the resized grid: {} != {expected_w}",
        short[2]
    );
    let expected_h = (expected_w * frameshelf_ui::layout::CARD_THUMB_RATIO).round()
        + frameshelf_ui::layout::CARD_TEXT_H;
    assert!(
        (short[3] - expected_h).abs() < 0.5,
        "card height must follow the fixed aspect ratio: {} != {expected_h}",
        short[3]
    );

    // Ctrl+wheel down increases columns (max 10); Ctrl+wheel up decreases them (min 1,
    // where each row becomes a horizontal details row like Windows Explorer).
    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    let wheel = |rt: &mut Runtime<AppState>, dy: f32| {
        rt.wheel_event(
            rune::WheelEvent::new(0.0, dy)
                .at(x, y)
                .mods(Mods::CTRL)
                .phase(rune::GesturePhase::Moved)
                .notch(true)
                .ticks(Some(dy.signum())),
        );
        rt.frame(DT);
    };
    let before_cols = rt.state.browse.items_per_row;
    let before_width = rt.state.grid_metrics().card_width;
    wheel(&mut rt, -120.0);
    assert!(
        rt.state.browse.items_per_row > before_cols,
        "wheel down must increase items per row: {before_cols} -> {}",
        rt.state.browse.items_per_row
    );
    let after_width = rt.state.grid_metrics().card_width;
    assert!(
        after_width < before_width,
        "more columns must shrink cards to keep filling the width: {before_width} -> {after_width}"
    );
    for _ in 0..12 {
        wheel(&mut rt, -120.0);
    }
    assert_eq!(rt.state.browse.items_per_row, 10);
    let ten_col_width = rt.state.grid_metrics().card_width;
    assert_eq!(rt.state.grid_columns(), 10);
    let grid_width = rt.state.grid_available_width();
    assert!(
        (10.0 * ten_col_width + frameshelf_ui::layout::GRID_GAP * 9.0 - grid_width).abs() < 0.75,
        "ten columns must still span the grid width"
    );
    for _ in 0..12 {
        wheel(&mut rt, 120.0);
    }
    assert_eq!(rt.state.browse.items_per_row, 1);
    assert_eq!(rt.state.grid_columns(), 1);
    let detail_metrics = rt.state.grid_metrics();
    let grid_width = rt.state.grid_available_width();
    assert!(
        (detail_metrics.card_width - grid_width).abs() < 0.75,
        "one item per row must span the grid width: {} != {grid_width}",
        detail_metrics.card_width
    );
    assert_eq!(
        detail_metrics.card_height,
        frameshelf_ui::layout::DETAIL_ROW_H
    );
    let detail = rt
        .presented(&format!("card-{short_id}"))
        .expect("details row for short item")
        .0;
    assert!(
        (detail[2] - grid_width).abs() < 0.75,
        "details row width {} != {grid_width}",
        detail[2]
    );
    assert!(
        (detail[3] - frameshelf_ui::layout::DETAIL_ROW_H).abs() < 0.5,
        "details row height {} != {}",
        detail[3],
        frameshelf_ui::layout::DETAIL_ROW_H
    );
    let thumb = rt
        .presented(&format!("thumb-{short_id}"))
        .expect("details row thumbnail")
        .0;
    let label = rt
        .presented(&format!("card-label-{short_id}"))
        .expect("details row file name")
        .0;
    assert!(
        thumb[0] + thumb[2] <= label[0] + 0.5 && thumb[1] < label[1],
        "details row should place the thumbnail left of the file name: thumb={thumb:?} label={label:?}"
    );
    let meta = elem_text(&rt, &format!("card-meta-{short_id}")).expect("details row metadata");
    assert!(
        meta.contains("1 B") && !meta.contains("修改") && !meta.contains("图片"),
        "details row metadata should include size without kind or modified time: {meta}"
    );
    assert!(
        rt.presented(&format!("card-extra-{short_id}")).is_none(),
        "details row should no longer show folder information"
    );
    let kind = rt
        .presented(&format!("card-kind-{short_id}"))
        .expect("details row kind badge")
        .0;
    assert!(
        kind[0] > label[0],
        "kind badge should be placed on the right side: kind={kind:?} label={label:?}"
    );
    let kind_text = elem_text(&rt, &format!("card-kind-{short_id}")).expect("kind text");
    assert_eq!(kind_text, "图片");
    let _ = rt
        .presented(&format!("card-rating-{short_id}"))
        .expect("details row rating");

    // Zooming back out one step restores the two-column card grid.
    wheel(&mut rt, -120.0);
    assert_eq!(rt.state.browse.items_per_row, 2);
    let two_col_width = rt.state.grid_metrics().card_width;
    assert_eq!(rt.state.grid_columns(), 2);
    assert!(
        two_col_width > ten_col_width,
        "fewer columns must enlarge cards: {ten_col_width} -> {two_col_width}"
    );
    let grid_width = rt.state.grid_available_width();
    assert!(
        (2.0 * two_col_width + frameshelf_ui::layout::GRID_GAP - grid_width).abs() < 0.75,
        "two columns must still span the grid width"
    );
}

#[test]
fn detail_row_shows_video_resolution_and_duration_on_the_left() {
    let mut fx = Fixture::new("detail-video-meta");
    let id = fx.add_file("clip.mp4", MediaKind::Video, b"video-data");
    fx.store
        .save_metadata(
            id,
            &MediaMetadata {
                width: Some(800),
                height: Some(450),
                duration_ms: Some(5_000),
                ..MediaMetadata::default()
            },
        )
        .unwrap();
    let mut rt = runtime_with(fx.state());
    rt.update(|s, _tx| s.set_items_per_row(1));
    frame(&mut rt);
    let meta_key = format!("card-meta-{id}");
    let meta = elem_text(&rt, &meta_key).expect("video detail metadata");
    assert!(
        meta.contains("800 × 450") && meta.contains("00:05"),
        "video metadata should show resolution and duration: {meta}"
    );
    let meta_rect = rt.presented(&meta_key).expect("metadata rect").0;
    let kind_rect = rt
        .presented(&format!("card-kind-{id}"))
        .expect("kind badge rect")
        .0;
    assert!(
        meta_rect[0] + meta_rect[2] <= kind_rect[0] + 0.5,
        "video resolution and duration must stay on the left of the kind badge: meta={meta_rect:?} kind={kind_rect:?}"
    );
}

#[test]
fn reordering_grid_keeps_scroll_offset() {
    let mut fx = Fixture::new("排序保持滚动");
    for index in 0..60 {
        let size = if index % 2 == 0 {
            vec![b'x'; 1]
        } else {
            vec![b'x'; (60 - index) as usize]
        };
        fx.add_file(&format!("img{index:02}.jpg"), MediaKind::Image, &size);
    }
    let mut rt = runtime_with(fx.state());
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.max_y.get() > 0.0,
        "grid must be scrollable with 60 items"
    );

    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-4.0)),
    );
    rt.frame(DT);
    rt.frame(DT);
    let before_y = rt.state.scroll_probe.y.get();
    assert!(before_y > 0.0, "grid should have scrolled down");

    // Select the first visible card (the runtime's implicit scroll anchor before sorting).
    let first_visible_index = 4 * rt.state.grid_columns();
    let selected_id = rt.state.browse.items[first_visible_index].record.id;
    let before_order: Vec<i64> = rt
        .state
        .browse
        .items
        .iter()
        .map(|item| item.record.id)
        .collect();
    rt.update(|s, _tx| s.select_single(selected_id));
    rt.frame(DT);

    rt.update(|s, _tx| s.set_sort(frameshelf_core::models::MediaSortField::Size, true));
    wait_until(&mut rt, "sort size descending", |s| {
        s.browse.sort_field == frameshelf_core::models::MediaSortField::Size
            && s.browse.sort_descending
            && !s.browse.is_loading
    });
    for _ in 0..4 {
        rt.frame(DT);
    }
    let after_order: Vec<i64> = rt
        .state
        .browse
        .items
        .iter()
        .map(|item| item.record.id)
        .collect();
    assert_ne!(
        before_order, after_order,
        "sorting should reorder the grid items"
    );
    assert_eq!(rt.state.browse.selection.primary, Some(selected_id));
    let after_y = rt.state.scroll_probe.y.get();
    assert!(
        (after_y - before_y).abs() <= 1.0,
        "reordering must keep the scrollbar position: {before_y} -> {after_y}"
    );

    rt.update(|s, _tx| s.set_sort_descending(false));
    wait_until(&mut rt, "sort size ascending", |s| {
        !s.browse.sort_descending && !s.browse.is_loading
    });
    for _ in 0..4 {
        rt.frame(DT);
    }
    let final_y = rt.state.scroll_probe.y.get();
    assert!(
        (final_y - before_y).abs() <= 1.0,
        "reversing sort must keep the scrollbar position: {before_y} -> {final_y}"
    );
}

#[test]
fn switching_folder_returns_browse_scroll_to_top() {
    let mut fx = Fixture::new("切换文件夹回到顶部");
    for index in 0..60 {
        fx.add_file(&format!("A/img{index:02}.jpg"), MediaKind::Image, b"x");
    }
    fx.add_file("B/only.jpg", MediaKind::Image, b"x");
    let mut rt = runtime_with(fx.state());
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.max_y.get() > 0.0,
        "grid must be scrollable with 60 items"
    );

    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-4.0)),
    );
    rt.frame(DT);
    rt.frame(DT);
    assert!(
        rt.state.scroll_probe.y.get() > 0.0,
        "grid should have scrolled down before switching folders"
    );

    rt.update(|s, _| s.select_folder(FolderKey::library("B")));
    wait_until(&mut rt, "folder B items", |s| {
        !s.browse.is_loading && s.browse.items.len() == 1
    });
    for _ in 0..4 {
        rt.frame(DT);
    }
    assert_eq!(
        rt.state.scroll_probe.y.get(),
        0.0,
        "switching folder must reset the scroll probe to the top"
    );
    assert_eq!(
        rt.scroll_offset_f64("browse-grid-scroll"),
        Some((0.0, 0.0)),
        "switching folder must reset the grid scroll offset to the top"
    );
}
