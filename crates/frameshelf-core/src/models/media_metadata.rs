//! 媒体技术元数据（对应旧版 `Models/MediaMetadata.cs`）。
//!
//! 旧版 `Duration` 为 `TimeSpan?`，数据库 `media_metadata.duration_ms` 存毫秒整数；
//! Rust 侧使用 `duration_ms: Option<i64>`（序列化名 `durationMs`，同时接受别名 `duration`）。
//! 旧版 `ExtractedAt` 默认 `DateTimeOffset.UtcNow`，Rust 侧保存 RFC 3339 文本；
//! [`Default`] 无法取得当前时间，因此默认空字符串，由服务层在提取时填充（对应旧版
//! `SqliteLibraryStore.SaveMetadataAsync` 在缺省时写入 `UtcNow` 的行为）。

use serde::{Deserialize, Serialize};

/// 从媒体文件提取并保存在资源库中的技术元数据。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaMetadata {
    /// 宽度（像素）。
    pub width: Option<i32>,
    /// 高度（像素）。
    pub height: Option<i32>,
    /// 时长（毫秒）；旧版类型为 `TimeSpan?`，写入数据库时取 `(long)duration.TotalMilliseconds`。
    #[serde(alias = "duration")]
    pub duration_ms: Option<i64>,
    /// 视频编码名。
    pub video_codec: Option<String>,
    /// 音频编码名。
    pub audio_codec: Option<String>,
    /// 整体码率（比特每秒）。
    pub bitrate: Option<i64>,
    /// 帧率（每秒帧数）。
    pub frame_rate: Option<f64>,
    /// 提取时间（保留旧版写入的 UTC ISO 8601 / RFC 3339 文本；默认空字符串由服务层填充）。
    pub extracted_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_has_empty_optional_fields() {
        let metadata = MediaMetadata::default();
        assert_eq!(metadata.width, None);
        assert_eq!(metadata.height, None);
        assert_eq!(metadata.duration_ms, None);
        assert_eq!(metadata.video_codec, None);
        assert_eq!(metadata.audio_codec, None);
        assert_eq!(metadata.bitrate, None);
        assert_eq!(metadata.frame_rate, None);
        assert_eq!(metadata.extracted_at, "");
    }

    #[test]
    fn serializes_camel_case_and_nulls() {
        let metadata = MediaMetadata::default();
        let value = serde_json::to_value(&metadata).unwrap();
        assert_eq!(
            value,
            json!({
                "width": null,
                "height": null,
                "durationMs": null,
                "videoCodec": null,
                "audioCodec": null,
                "bitrate": null,
                "frameRate": null,
                "extractedAt": ""
            })
        );
    }

    #[test]
    fn round_trips_all_fields() {
        let metadata = MediaMetadata {
            width: Some(1920),
            height: Some(1080),
            duration_ms: Some(123_456),
            video_codec: Some("AVC".to_string()),
            audio_codec: Some("AAC".to_string()),
            bitrate: Some(1_355_628),
            frame_rate: Some(30.0),
            extracted_at: "2026-12-19T08:30:00.0000000+00:00".to_string(),
        };
        let value = serde_json::to_value(&metadata).unwrap();
        assert_eq!(
            value,
            json!({
                "width": 1920,
                "height": 1080,
                "durationMs": 123456,
                "videoCodec": "AVC",
                "audioCodec": "AAC",
                "bitrate": 1355628,
                "frameRate": 30.0,
                "extractedAt": "2026-12-19T08:30:00.0000000+00:00"
            })
        );
        let back: MediaMetadata = serde_json::from_value(value).unwrap();
        assert_eq!(back, metadata);
    }

    #[test]
    fn missing_fields_default_and_duration_alias_is_accepted() {
        let metadata: MediaMetadata = serde_json::from_str(r#"{ "duration": 2000 }"#).unwrap();
        assert_eq!(metadata.duration_ms, Some(2000));
        assert_eq!(metadata.width, None);
        assert_eq!(metadata.extracted_at, "");
    }
}
