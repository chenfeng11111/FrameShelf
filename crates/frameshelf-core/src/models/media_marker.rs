//! 视频进度标记（对应旧版 `Models/MediaMarker.cs`）。

use serde::{Deserialize, Serialize};

/// 视频上的进度标记（书签）：以毫秒表示的位置，外加可选的一行备注。
/// 标记属于单个媒体项，保存在资源库数据库中。
///
/// `created_at` 旧版为 `DateTimeOffset`（UTC ISO 8601 `"O"` 格式），Rust 侧保留
/// RFC 3339 文本原样。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaMarker {
    /// 标记 id。
    pub id: i64,
    /// 所属媒体 id。
    pub media_id: i64,
    /// 从视频开头算起的位置，单位为毫秒；绝不会为负数。
    pub position_ms: i64,
    /// 显示在标记旁边的可选备注；标记只用来记录时间点时为空字符串。
    pub note: String,
    /// 创建时间（保留旧版写入的 UTC ISO 8601 / RFC 3339 文本）。
    pub created_at: String,
}

impl MediaMarker {
    /// 标记保留的最长备注；更长的输入在保存时会被截断。
    pub const MAX_NOTE_LENGTH: usize = 200;

    /// 清理备注并限制其长度，使存入数据库的值总能放进标记块中。结果为空表示「无备注」。
    ///
    /// 与旧版一致：先去除首尾空白，再截断到 [`Self::MAX_NOTE_LENGTH`] 个字符。
    pub fn normalize_note(note: Option<&str>) -> String {
        let trimmed = note.unwrap_or_default().trim();
        trimmed.chars().take(Self::MAX_NOTE_LENGTH).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_note_trims_and_truncates() {
        assert_eq!(MediaMarker::normalize_note(None), "");
        assert_eq!(MediaMarker::normalize_note(Some("   ")), "");
        assert_eq!(MediaMarker::normalize_note(Some("  开场  ")), "开场");

        let exact = "标".repeat(MediaMarker::MAX_NOTE_LENGTH);
        assert_eq!(MediaMarker::normalize_note(Some(&exact)), exact);

        let long = "标".repeat(MediaMarker::MAX_NOTE_LENGTH + 10);
        let normalized = MediaMarker::normalize_note(Some(&long));
        assert_eq!(normalized.chars().count(), MediaMarker::MAX_NOTE_LENGTH);
        assert_eq!(normalized, exact);
        assert_eq!(MediaMarker::MAX_NOTE_LENGTH, 200);
    }

    #[test]
    fn default_and_serde_round_trip() {
        let marker = MediaMarker::default();
        assert_eq!(marker.id, 0);
        assert_eq!(marker.media_id, 0);
        assert_eq!(marker.position_ms, 0);
        assert_eq!(marker.note, "");
        assert_eq!(marker.created_at, "");

        let marker = MediaMarker {
            id: 5,
            media_id: 7,
            position_ms: 12_345,
            note: "开头".to_string(),
            created_at: "2026-12-19T08:30:00.0000000+00:00".to_string(),
        };
        let value = serde_json::to_value(&marker).unwrap();
        assert_eq!(
            value,
            json!({
                "id": 5,
                "mediaId": 7,
                "positionMs": 12345,
                "note": "开头",
                "createdAt": "2026-12-19T08:30:00.0000000+00:00"
            })
        );
        let back: MediaMarker = serde_json::from_value(value).unwrap();
        assert_eq!(back, marker);
    }

    #[test]
    fn missing_fields_deserialize_with_defaults() {
        let marker: MediaMarker = serde_json::from_str(r#"{ "positionMs": 500 }"#).unwrap();
        assert_eq!(marker.position_ms, 500);
        assert_eq!(marker.id, 0);
        assert_eq!(marker.note, "");
        assert_eq!(marker.created_at, "");
    }
}
