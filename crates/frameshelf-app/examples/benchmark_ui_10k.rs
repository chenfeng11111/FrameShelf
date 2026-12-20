//! 10k 媒体库 Rune 界面层无头性能基准（Phase 5 / P5-12）。
//!
//! 用法：
//! `cargo run --release -p frameshelf-app --example benchmark_ui_10k -- 10000`
//!
//! 使用 headless Runtime（CPU 布局与绘制，不依赖 GPU）测量：加载 10k 资源库、
//! 首次渲染、评分筛选重载、以及连续滚轮滚动时的每帧耗时。

use std::sync::Arc;
use std::time::Instant;

use frameshelf_core::models::{MediaKind, MediaLocationKind, MediaMetadata, MediaRecord};
use frameshelf_core::services::library;
use frameshelf_core::traits::LibraryBackend;
use frameshelf_ui::app_state::{AppState, RatingFilter};
use frameshelf_ui::services::LibraryServices;
use rune::{Env, GesturePhase, TextEdit, WheelEvent};

const TS: &str = "2026-01-01T00:00:00.0000000+00:00";
const DT: f64 = 1.0 / 60.0;
const SCROLL_FRAMES: usize = 60;

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .filter(|value| *value >= 100)
        .unwrap_or(10_000);
    let video_count = count / 5;
    let folder_count = count.clamp(50, 120) / 2;

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("BenchUiLibrary");
    let root_text = root.to_string_lossy().into_owned();
    let library = library::create(&root_text, "BenchUiLibrary")?;
    let store = library::open_store(&library)?;

    let mut records = Vec::with_capacity(count);
    for index in 0..count {
        let folder_index = index % folder_count;
        let folder = format!("分类{}\\子目录{}", folder_index % 10, folder_index);
        let kind = if index % 5 == 0 {
            MediaKind::Video
        } else {
            MediaKind::Image
        };
        let extension = if kind == MediaKind::Video {
            "mp4"
        } else {
            "jpg"
        };
        let file_name = format!("media_{index:06}.{extension}");
        let stored_path = format!("{folder}\\{file_name}");
        records.push(MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path,
            folder,
            file_name,
            kind,
            size_bytes: 1024 + (index as i64 % 997),
            last_write_time: TS.to_string(),
            imported_at: TS.to_string(),
            rating: (index % 6) as i32,
        });
    }
    let mut video_ids = Vec::with_capacity(video_count);
    for chunk in records.chunks(1000) {
        let inserted = store.add_media(chunk)?;
        for record in inserted {
            if record.kind == MediaKind::Video {
                video_ids.push(record.id);
            }
        }
    }
    for (position, media_id) in video_ids.iter().enumerate() {
        let duration_ms = ((position % 400) as i64 + 1) * 1000;
        let metadata = MediaMetadata {
            width: Some(1920),
            height: Some(1080),
            duration_ms: Some(duration_ms),
            video_codec: Some("AVC".to_string()),
            audio_codec: Some("AAC".to_string()),
            bitrate: Some(4_000_000),
            frame_rate: Some(30.0),
            extracted_at: TS.to_string(),
        };
        store.save_metadata(*media_id, &metadata)?;
    }
    let seeded_videos = video_ids.len();

    let backend: Arc<dyn LibraryBackend> = store.clone();
    let services = Arc::new(LibraryServices::minimal(library.clone(), backend));
    let mut state = AppState::default();
    let start = Instant::now();
    state.install_library_services_sync(services)?;
    let install_load_ms = elapsed_ms(start);
    assert_eq!(state.browse.items.len(), count);

    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 800.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(state)
        .headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
    let start = Instant::now();
    rt.frame(0.0);
    let initial_frame_ms = elapsed_ms(start);
    assert_eq!(rt.state.browse.items.len(), count);
    assert!(rt.state.scroll_probe.max_y.get() > 0.0);

    // Rating filter: AtLeast(4) keeps ~1/3 of the generated rows.
    rt.state.browse.rating_filter = RatingFilter::AtLeast(4);
    let start = Instant::now();
    rt.state.reload_browse_sync(true);
    rt.frame(0.0);
    let filter_reload_ms = elapsed_ms(start);
    let filter_result_count = rt.state.browse.items.len();
    assert!(filter_result_count > 0 && filter_result_count < count);

    // Restore all media and measure continuous one-row-per-notch scrolling.
    rt.state.browse.rating_filter = RatingFilter::All;
    rt.state.browse.search_edit = TextEdit::default();
    rt.state.reload_browse_sync(true);
    rt.frame(0.0);
    assert_eq!(rt.state.browse.items.len(), count);
    let (x, y) = rt.find("browse-grid-scroll").expect("browse grid viewport");

    let mut frame_times = Vec::with_capacity(SCROLL_FRAMES);
    let scroll_start = Instant::now();
    for _ in 0..SCROLL_FRAMES {
        rt.wheel_event(
            WheelEvent::new(0.0, -120.0)
                .at(x, y)
                .phase(GesturePhase::Moved)
                .notch(true)
                .ticks(Some(-1.0)),
        );
        let frame_start = Instant::now();
        rt.frame(DT);
        frame_times.push(elapsed_ms(frame_start));
    }
    let scroll_total_ms = elapsed_ms(scroll_start);
    let scroll_avg_frame_ms = frame_times.iter().sum::<f64>() / frame_times.len() as f64;
    let scroll_max_frame_ms = frame_times.iter().copied().fold(0.0_f64, f64::max);
    assert!(rt.state.scroll_probe.y.get() > 0.0);

    drop(store);
    drop(rt);
    println!(
        "{{\n  \"media_count\": {count},\n  \"video_count\": {seeded_videos},\n  \"install_load_ms\": {install_load_ms:.2},\n  \"initial_frame_ms\": {initial_frame_ms:.2},\n  \"filter_reload_ms\": {filter_reload_ms:.2},\n  \"filter_result_count\": {filter_result_count},\n  \"scroll_frames\": {SCROLL_FRAMES},\n  \"scroll_avg_frame_ms\": {scroll_avg_frame_ms:.2},\n  \"scroll_max_frame_ms\": {scroll_max_frame_ms:.2},\n  \"scroll_total_ms\": {scroll_total_ms:.2}\n}}"
    );
    Ok(())
}
