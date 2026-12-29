//! 10k 媒体库性能基准（Phase 5 / P5-12）。
//!
//! 用法：
//! `cargo run --release -p frameshelf-core --example benchmark_10k -- 10000`
//!
//! 输出 JSON 指标：建库/写入耗时、重新打开耗时、浏览查询/筛选/搜索/排序、
//! 文件夹聚合、视频时长查询与查重分组耗时。由 `scripts/benchmark-10k.ps1`
//! 调用并附加进程峰值内存。

use std::time::Instant;

use frameshelf_core::models::{
    MediaKind, MediaLocationKind, MediaMetadata, MediaQuery, MediaRecord, MediaSortField,
    SortDirection,
};
use frameshelf_core::rules::duplicate_grouping;
use frameshelf_core::services::library;
use frameshelf_core::traits::LibraryBackend;

const TS: &str = "2026-01-01T00:00:00.0000000+00:00";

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
    let root = temp.path().join("BenchLibrary");
    let root_text = root.to_string_lossy().into_owned();

    let start = Instant::now();
    let library = library::create(&root_text, "BenchLibrary")?;
    let store = library::open_store(&library)?;
    let create_ms = elapsed_ms(start);

    // 预置媒体记录：约 80% 图片、20% 视频，分散到多级文件夹。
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

    let seed_start = Instant::now();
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
    let seed_ms = elapsed_ms(seed_start);
    let seeded_videos = video_ids.len();
    drop(store);

    // 重新打开（模拟应用启动打开资源库）。
    let reopen_start = Instant::now();
    let library::OpenOutcome::Opened(opened) = library::open_checked(&root_text)? else {
        return Err("基准资源库意外损坏".into());
    };
    let reopen_ms = elapsed_ms(reopen_start);
    let store = opened.store;
    let backend: &dyn LibraryBackend = &*store;

    let start = Instant::now();
    let all = backend.query_media(&MediaQuery::default())?;
    let query_all_ms = elapsed_ms(start);
    assert_eq!(all.len(), count);

    let scope_folder = "分类0\\子目录0".to_string();
    let folder_query = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(scope_folder),
        include_subfolders: false,
        ..MediaQuery::default()
    };
    let start = Instant::now();
    let folder_items = backend.query_media(&folder_query)?;
    let query_folder_ms = elapsed_ms(start);
    assert!(!folder_items.is_empty());

    let search_query = MediaQuery {
        search_text: Some("media_00004".to_string()),
        ..MediaQuery::default()
    };
    let start = Instant::now();
    let search_items = backend.query_media(&search_query)?;
    let search_ms = elapsed_ms(start);
    assert!(!search_items.is_empty());

    let duration_query = MediaQuery {
        sort_field: MediaSortField::Duration,
        sort_direction: SortDirection::Descending,
        ..MediaQuery::default()
    };
    let start = Instant::now();
    let sorted = backend.query_media(&duration_query)?;
    let sort_duration_ms = elapsed_ms(start);
    assert_eq!(sorted.len(), count);

    let start = Instant::now();
    let folders = backend.get_folders()?;
    let folders_ms = elapsed_ms(start);
    assert!(!folders.is_empty());

    let start = Instant::now();
    let video_durations = backend.query_video_durations(&MediaQuery::default())?;
    let video_durations_ms = elapsed_ms(start);
    assert_eq!(video_durations.len(), seeded_videos);

    let start = Instant::now();
    let (groups, _candidates) = duplicate_grouping::regroup(&video_durations, 1000, false);
    let duplicate_regroup_ms = elapsed_ms(start);
    let duplicate_groups = groups.len();

    let metadata_rows = format!(
        "{{\n  \"media_count\": {count},\n  \"video_count\": {seeded_videos},\n  \"create_ms\": {create_ms:.2},\n  \"seed_ms\": {seed_ms:.2},\n  \"reopen_ms\": {reopen_ms:.2},\n  \"query_all_ms\": {query_all_ms:.2},\n  \"query_folder_ms\": {query_folder_ms:.2},\n  \"search_ms\": {search_ms:.2},\n  \"sort_duration_desc_ms\": {sort_duration_ms:.2},\n  \"folders_ms\": {folders_ms:.2},\n  \"video_durations_ms\": {video_durations_ms:.2},\n  \"duplicate_regroup_ms\": {duplicate_regroup_ms:.2},\n  \"duplicate_groups\": {duplicate_groups}\n}}"
    );
    println!("{metadata_rows}");
    Ok(())
}
