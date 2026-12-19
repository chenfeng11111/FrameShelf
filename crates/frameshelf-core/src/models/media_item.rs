//! 导入/选择时发现的媒体文件（对应旧版 `Models/MediaItem.cs`）。
//!
//! 旧版 `LastWriteTime` 为 `DateTime`；Rust 侧使用字符串保存时间戳文本，
//! 由扫描/导入服务写入。旧版读取文件信息的 `FromFile` 涉及 IO，未移植到模型层。

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::media_kind::MediaKind;

/// 在所选文件夹中发现的一个图片或视频。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    /// 文件完整路径。
    pub file_path: String,
    /// 文件名（含扩展名）。
    pub file_name: String,
    /// 图片或视频。
    pub kind: MediaKind,
    /// 文件大小（字节）。
    pub size_bytes: i64,
    /// 文件最后修改时间文本（保留旧版写入的时间文本）。
    pub last_write_time: String,
}

impl MediaItem {
    /// 扩展名（去掉前导 `.` 并转大写，例如 `JPG`）。
    pub fn extension(&self) -> String {
        Path::new(&self.file_path)
            .extension()
            .map(|extension| {
                extension
                    .to_string_lossy()
                    .trim_start_matches('.')
                    .to_uppercase()
            })
            .unwrap_or_default()
    }

    /// 媒体类型显示文本：`图片` 或 `视频`。
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            MediaKind::Image => "图片",
            MediaKind::Video => "视频",
        }
    }

    /// 文件大小显示文本（旧版 `FormatSize`：按 1024 进位，非字节单位保留至多 1 位小数）。
    pub fn size_text(&self) -> String {
        format_size(self.size_bytes)
    }

    /// 最后修改时间显示文本（旧版 `ToString("yyyy-MM-dd HH:mm")`）。
    ///
    /// 若 `last_write_time` 为 `YYYY-MM-DDTHH:MM...` 形式，则替换日期与时间之间的 `T`
    /// 并截取到分钟；否则原样返回。
    pub fn last_write_time_text(&self) -> String {
        if self.last_write_time.as_bytes().get(10) == Some(&b'T')
            && let (Some(date), Some(time)) = (
                self.last_write_time.get(..10),
                self.last_write_time.get(11..16),
            )
        {
            return format!("{date} {time}");
        }

        self.last_write_time.clone()
    }
}

/// 旧版 `MediaItem.FormatSize`。
fn format_size(bytes: i64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

    let mut value = bytes as f64;
    let mut unit = 0usize;

    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        let formatted = format!("{value:.1}");
        let trimmed = formatted.strip_suffix(".0").unwrap_or(&formatted);
        format!("{trimmed} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_item(size_bytes: i64) -> MediaItem {
        MediaItem {
            file_path: r"D:\Photos\旅行\a.jpg".to_string(),
            file_name: "a.jpg".to_string(),
            kind: MediaKind::Image,
            size_bytes,
            last_write_time: "2026-12-19T08:30:00+00:00".to_string(),
        }
    }

    #[test]
    fn derived_texts_match_legacy_formatting() {
        let item = sample_item(512);
        assert_eq!(item.extension(), "JPG");
        assert_eq!(item.kind_label(), "图片");
        assert_eq!(item.size_text(), "512 B");
        assert_eq!(item.last_write_time_text(), "2026-12-19 08:30");

        let mut video = item.clone();
        video.file_path = r"D:\Videos\clip.MP4".to_string();
        video.kind = MediaKind::Video;
        assert_eq!(video.extension(), "MP4");
        assert_eq!(video.kind_label(), "视频");
    }

    #[test]
    fn size_text_uses_binary_units_and_one_decimal() {
        assert_eq!(sample_item(1024).size_text(), "1 KB");
        assert_eq!(sample_item(1536).size_text(), "1.5 KB");
        assert_eq!(sample_item(1024 * 1024).size_text(), "1 MB");
        assert_eq!(sample_item(1024 * 1024 * 1024).size_text(), "1 GB");
        assert_eq!(
            sample_item(1024_i64 * 1024 * 1024 * 1024).size_text(),
            "1 TB"
        );
        assert_eq!(sample_item(0).size_text(), "0 B");
        assert_eq!(sample_item(1023).size_text(), "1023 B");
    }

    #[test]
    fn extension_is_empty_when_missing() {
        let mut item = sample_item(1);
        item.file_path = r"D:\Photos\no_extension".to_string();
        assert_eq!(item.extension(), "");
    }

    #[test]
    fn last_write_time_text_falls_back_when_not_iso() {
        let mut item = sample_item(1);
        item.last_write_time = "2026-12-19 08:30".to_string();
        assert_eq!(item.last_write_time_text(), "2026-12-19 08:30");
    }

    #[test]
    fn serializes_camel_case_fields() {
        let item = sample_item(2048);
        let value = serde_json::to_value(&item).unwrap();
        assert_eq!(
            value,
            json!({
                "filePath": r"D:\Photos\旅行\a.jpg",
                "fileName": "a.jpg",
                "kind": "image",
                "sizeBytes": 2048,
                "lastWriteTime": "2026-12-19T08:30:00+00:00"
            })
        );
        let back: MediaItem = serde_json::from_value(value).unwrap();
        assert_eq!(back, item);
    }
}
