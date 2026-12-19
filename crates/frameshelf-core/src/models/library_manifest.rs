//! 资源库标识文件内容（对应旧版 `Models/LibraryManifest.cs`）。
//!
//! `.frameshelf/library.json` 的内容；该文件存在即表示某个文件夹是一个资源库。
//! JSON 字段名为 `formatVersion`、`name`、`createdAt`，与旧版
//! `PropertyNamingPolicy = JsonNamingPolicy.CamelCase` 一致；缺少字段时使用默认值。

use serde::{Deserialize, Serialize};

use super::library::Library;

/// `.frameshelf/library.json` 的内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryManifest {
    /// 资源库格式版本；当前只接受 [`Library::CURRENT_FORMAT_VERSION`]（1）。
    pub format_version: i32,
    /// 资源库显示名称；旧版默认空字符串。
    pub name: String,
    /// 创建时间；旧版为 `DateTimeOffset`（创建时写入 `DateTimeOffset.UtcNow`），
    /// Rust 侧保留旧版写入的 ISO 8601 / RFC 3339 文本原样；缺失字段时为空字符串。
    pub created_at: String,
}

impl Default for LibraryManifest {
    fn default() -> Self {
        Self {
            format_version: Library::CURRENT_FORMAT_VERSION,
            name: String::new(),
            created_at: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_uses_current_format_version() {
        let manifest = LibraryManifest::default();
        assert_eq!(manifest.format_version, 1);
        assert_eq!(manifest.format_version, Library::CURRENT_FORMAT_VERSION);
        assert_eq!(manifest.name, "");
        assert_eq!(manifest.created_at, "");
    }

    #[test]
    fn serializes_camel_case_fields_in_legacy_order() {
        let manifest = LibraryManifest {
            format_version: 1,
            name: "示例资源库".to_string(),
            created_at: "2026-12-19T08:30:00+00:00".to_string(),
        };
        let json = serde_json::to_string(&manifest).unwrap();
        assert_eq!(
            json,
            r#"{"formatVersion":1,"name":"示例资源库","createdAt":"2026-12-19T08:30:00+00:00"}"#
        );

        let value = serde_json::to_value(&manifest).unwrap();
        assert_eq!(
            value,
            json!({
                "formatVersion": 1,
                "name": "示例资源库",
                "createdAt": "2026-12-19T08:30:00+00:00"
            })
        );
        let back: LibraryManifest = serde_json::from_value(value).unwrap();
        assert_eq!(back, manifest);
    }

    #[test]
    fn missing_fields_deserialize_with_defaults() {
        let manifest: LibraryManifest = serde_json::from_str("{}").unwrap();
        assert_eq!(manifest, LibraryManifest::default());

        let partial: LibraryManifest = serde_json::from_str(r#"{ "name": "只有名称" }"#).unwrap();
        assert_eq!(partial.format_version, 1);
        assert_eq!(partial.name, "只有名称");
        assert_eq!(partial.created_at, "");
    }

    #[test]
    fn round_trips_legacy_manifest_json() {
        let json = r#"{
            "formatVersion": 1,
            "name": "示例资源库",
            "createdAt": "2026-12-19T08:30:00+00:00"
        }"#;
        let manifest: LibraryManifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.format_version, 1);
        assert_eq!(manifest.name, "示例资源库");
        assert_eq!(manifest.created_at, "2026-12-19T08:30:00+00:00");
    }
}
