use std::collections::BTreeMap;

use crate::models::{AppSettings, RecentLibrary, WindowSize};
use crate::rules::{browse_zoom, column_ratios, duplicate_grouping, playback_rates, rating_note};

use super::recent::{MAX_RECENT_LIBRARIES, equals_ignore_case};

/// 存储的弹窗尺寸上限：超过该值即视为损坏的值。
pub const MAX_STORED_WINDOW_SIZE: f64 = 100_000.0;

/// 主窗口单个分隔条的宽度，单位为设备无关像素。
const SPLITTER_WIDTH: f64 = 5.0;

/// 默认主窗口宽度。
const DEFAULT_WINDOW_WIDTH: f64 = 1320.0;

/// 默认主窗口高度。
const DEFAULT_WINDOW_HEIGHT: f64 = 840.0;

/// 主窗口最小宽度。
const MIN_WINDOW_WIDTH: f64 = 800.0;

/// 主窗口最小高度。
const MIN_WINDOW_HEIGHT: f64 = 500.0;

/// 上下比例的默认值。
const DEFAULT_TOP_RATIO: f64 = 0.6;

/// 上下比例允许的最小值。
const MIN_TOP_RATIO: f64 = 0.15;

/// 上下比例允许的最大值。
const MAX_TOP_RATIO: f64 = 0.85;

/// 按既定边界清洗设置。
///
/// 逐项对应 `docs/DATA_COMPATIBILITY.md` §4.2：
///
/// 1. 窗口宽高：有限值取最小尺寸，非有限值回退默认值；
/// 2. 窗口位置：非有限值 → `None`；
/// 3. 旧像素栏宽换算为比例并清空；
/// 4. 三栏比例经 [`column_ratios::normalize`]；
/// 5. 查重预览比例夹到允许范围，非有限值回退默认值；
/// 6. 查重容差与画面相似度容差吸附到可用选项；
/// 7. 上下比例夹到允许范围，非有限值回退默认值；
/// 8. 每行数量夹到可用范围；
/// 9. 播放速度吸附到可用档位；
/// 10. 评分备注去首尾空白并截断到允许长度；
/// 11. 缩略图缓存上限负值回退默认值，`0` 保留为不限；
/// 12. 最近资源库跳过空 `path` 条目并限制条数；
/// 13. 弹窗尺寸丢弃空键与不可用尺寸，键去首尾空白，
///     大小写不敏感地覆盖重复键并保留原键写法。
pub fn sanitize(settings: &mut AppSettings) {
    settings.window_width = sanitize_size(
        settings.window_width,
        DEFAULT_WINDOW_WIDTH,
        MIN_WINDOW_WIDTH,
    );
    settings.window_height = sanitize_size(
        settings.window_height,
        DEFAULT_WINDOW_HEIGHT,
        MIN_WINDOW_HEIGHT,
    );

    settings.window_left = sanitize_coordinate(settings.window_left);
    settings.window_top = sanitize_coordinate(settings.window_top);

    migrate_legacy_column_widths(settings);
    let (left, right) =
        column_ratios::normalize(settings.left_column_ratio, settings.right_column_ratio);
    settings.left_column_ratio = left;
    settings.right_column_ratio = right;

    settings.duplicate_preview_ratio = sanitize_range(
        settings.duplicate_preview_ratio,
        AppSettings::MIN_DUPLICATE_PREVIEW_RATIO,
        AppSettings::MAX_DUPLICATE_PREVIEW_RATIO,
        AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO,
    );

    settings.duplicate_tolerance_ms =
        duplicate_grouping::resolve_tolerance(settings.duplicate_tolerance_ms).tolerance_ms;
    settings.duplicate_picture_tolerance_percent =
        duplicate_grouping::resolve_picture_tolerance(settings.duplicate_picture_tolerance_percent)
            .percent;

    settings.left_top_ratio = sanitize_ratio(settings.left_top_ratio);
    settings.right_top_ratio = sanitize_ratio(settings.right_top_ratio);
    settings.items_per_row = browse_zoom::clamp(settings.items_per_row);

    settings.playback_rate = playback_rates::normalize(settings.playback_rate);
    settings.playback_volume = settings.playback_volume.clamp(0, 100);
    let normalized_note = rating_note::normalize(Some(&settings.rating_note));
    settings.rating_note = normalized_note;

    if settings.thumbnail_cache_limit_bytes < 0 {
        settings.thumbnail_cache_limit_bytes = AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES;
    }

    settings.recent_libraries =
        sanitize_recent_libraries(std::mem::take(&mut settings.recent_libraries));
    settings.dialog_sizes = sanitize_dialog_sizes(std::mem::take(&mut settings.dialog_sizes));
    settings.skipped_version = settings
        .skipped_version
        .take()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
}

/// 把旧版像素栏宽换算为比例并清空像素字段。
///
/// 各栏位共享的宽度等于（清洗后的）窗口宽度减去两个 5 像素分隔条，最小为 1。
/// 存在的像素字段会覆盖对应的比例字段，随后两个像素字段都被清空。
fn migrate_legacy_column_widths(settings: &mut AppSettings) {
    let shared = (settings.window_width - 2.0 * SPLITTER_WIDTH).max(1.0);

    if let Some(left) = settings.left_column_width {
        settings.left_column_ratio = left / shared;
    }

    if let Some(right) = settings.right_column_width {
        settings.right_column_ratio = right / shared;
    }

    settings.left_column_width = None;
    settings.right_column_width = None;
}

fn sanitize_recent_libraries(entries: Vec<RecentLibrary>) -> Vec<RecentLibrary> {
    let mut sanitized = Vec::with_capacity(entries.len().min(MAX_RECENT_LIBRARIES));

    for entry in entries {
        if entry.path.trim().is_empty() {
            continue;
        }

        sanitized.push(entry);

        if sanitized.len() == MAX_RECENT_LIBRARIES {
            break;
        }
    }

    sanitized
}

fn sanitize_dialog_sizes(sizes: BTreeMap<String, WindowSize>) -> BTreeMap<String, WindowSize> {
    let mut sanitized = BTreeMap::new();

    for (key, size) in sizes {
        let trimmed = key.trim();

        if trimmed.is_empty() || !is_usable_size(size.width) || !is_usable_size(size.height) {
            continue;
        }

        insert_dialog_size(&mut sanitized, trimmed, size);
    }

    sanitized
}

/// 以大小写不敏感方式写入弹窗尺寸，保留已有键的写法（对应旧版不区分大小写的字典索引器）。
fn insert_dialog_size(sizes: &mut BTreeMap<String, WindowSize>, key: &str, size: WindowSize) {
    if let Some(existing_key) = sizes
        .keys()
        .find(|existing| equals_ignore_case(existing, key))
        .cloned()
    {
        sizes.insert(existing_key, size);
    } else {
        sizes.insert(key.to_string(), size);
    }
}

fn is_usable_size(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value <= MAX_STORED_WINDOW_SIZE
}

fn sanitize_range(value: f64, minimum: f64, maximum: f64, default_value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(minimum, maximum)
    } else {
        default_value
    }
}

fn sanitize_size(value: f64, default_value: f64, minimum: f64) -> f64 {
    if value.is_finite() {
        value.max(minimum)
    } else {
        default_value
    }
}

fn sanitize_ratio(value: f64) -> f64 {
    sanitize_range(value, MIN_TOP_RATIO, MAX_TOP_RATIO, DEFAULT_TOP_RATIO)
}

fn sanitize_coordinate(value: Option<f64>) -> Option<f64> {
    value.filter(|coordinate| coordinate.is_finite())
}
