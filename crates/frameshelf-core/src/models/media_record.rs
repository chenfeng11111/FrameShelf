//! 资源库中登记的媒体项（对应旧版 `Models/MediaRecord.cs`）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::media_kind::MediaKind;
use super::media_location_kind::MediaLocationKind;

/// 在资源库中登记的媒体项（媒体表中的一行）。
///
/// 时间戳字段（`last_write_time`、`imported_at`）旧版为 UTC ISO 8601 `"O"` 格式的
/// `DateTimeOffset`；Rust 侧保留原始 RFC 3339 文本，便于逐字节往返。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRecord {
    /// 稳定标识（自增主键）。
    pub id: i64,
    /// 库内文件或外部引用。
    pub location_kind: MediaLocationKind,
    /// 旧版属性名 `StoredPath`（数据库列 `path`）：
    /// `Library` 时相对于资源库根目录，`Referenced` 时为绝对路径。
    pub stored_path: String,
    /// `stored_path` 的目录部分；位于资源库根目录时为空字符串。
    pub folder: String,
    /// 文件名（含扩展名）。
    pub file_name: String,
    /// 图片或视频。
    pub kind: MediaKind,
    /// 文件大小（字节）。
    pub size_bytes: i64,
    /// 文件最后修改时间（保留旧版写入的 RFC 3339 文本）。
    pub last_write_time: String,
    /// 导入时间（保留旧版写入的 RFC 3339 文本；旧版在插入时若为默认值则写 `UtcNow`）。
    pub imported_at: String,
    /// 0 表示未评分，否则为 1–5。
    pub rating: i32,
}

impl MediaRecord {
    /// 解析媒体记录对应的实际文件路径。
    ///
    /// - `Library`：`Path.Combine(libraryRoot, StoredPath)`（资源库整体移动后仍有效）；
    /// - `Referenced`：直接返回绝对路径 `StoredPath`；
    /// - `Library` 记录的 `StoredPath` 是绝对路径、含 `..`/盘符/根前缀或 `.frameshelf`
    ///   段时视为畸形，返回空路径（任何文件操作都不会落到资源库之外）。
    pub fn resolve_path(&self, library_root: impl AsRef<Path>) -> PathBuf {
        self.resolve_path_checked(library_root).unwrap_or_default()
    }

    /// 同 [`MediaRecord::resolve_path`]，但能区分畸形库内路径（返回 `None`）。
    pub fn resolve_path_checked(&self, library_root: impl AsRef<Path>) -> Option<PathBuf> {
        if self.location_kind == MediaLocationKind::Library {
            if !is_safe_library_relative_path(&self.stored_path) {
                return None;
            }
            Some(library_root.as_ref().join(&self.stored_path))
        } else {
            let path = PathBuf::from(&self.stored_path);
            if path.as_os_str().is_empty() {
                None
            } else {
                Some(path)
            }
        }
    }
}

fn is_safe_library_relative_path(stored_path: &str) -> bool {
    if stored_path.trim().is_empty() {
        return false;
    }
    let path = Path::new(stored_path);
    if path.is_absolute() {
        return false;
    }
    let mut saw_component = false;
    for component in path.components() {
        match component {
            std::path::Component::Normal(name) => {
                if name
                    .to_string_lossy()
                    .eq_ignore_ascii_case(super::library::Library::DATA_DIRECTORY_NAME)
                {
                    return false;
                }
                saw_component = true;
            }
            _ => return false,
        }
    }
    saw_component
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_record() -> MediaRecord {
        MediaRecord {
            id: 42,
            location_kind: MediaLocationKind::Library,
            stored_path: r"旅行\2024\a.jpg".to_string(),
            folder: r"旅行\2024".to_string(),
            file_name: "a.jpg".to_string(),
            kind: MediaKind::Image,
            size_bytes: 2048,
            last_write_time: "2026-12-19T08:30:00.0000000+00:00".to_string(),
            imported_at: "2026-12-19T08:31:00.0000000+00:00".to_string(),
            rating: 3,
        }
    }

    #[test]
    fn serialize_json_uses_camel_case_and_enum_text() {
        let record = sample_record();
        let value = serde_json::to_value(&record).unwrap();
        assert_eq!(
            value,
            json!({
                "id": 42,
                "locationKind": "library",
                "storedPath": r"旅行\2024\a.jpg",
                "folder": r"旅行\2024",
                "fileName": "a.jpg",
                "kind": "image",
                "sizeBytes": 2048,
                "lastWriteTime": "2026-12-19T08:30:00.0000000+00:00",
                "importedAt": "2026-12-19T08:31:00.0000000+00:00",
                "rating": 3
            })
        );
        let back: MediaRecord = serde_json::from_value(value).unwrap();
        assert_eq!(back, record);
    }

    #[test]
    fn resolve_path_joins_library_relative_path() {
        let record = sample_record();
        let root = Path::new(r"D:\Media\Library");
        assert_eq!(record.resolve_path(root), root.join(r"旅行\2024\a.jpg"));
        assert_eq!(
            record.resolve_path(r"D:\Media\Library"),
            PathBuf::from(r"D:\Media\Library\旅行\2024\a.jpg")
        );
    }

    #[test]
    fn resolve_path_returns_empty_for_malformed_library_stored_paths() {
        let root = Path::new(r"D:\Media\Library");
        for stored in [
            r"C:\Windows\system32\cmd.exe",
            r"..\outside.jpg",
            r"sub\..\..\outside.jpg",
            ".frameshelf/library.db",
            r"sub\.FRAMESHELF\x.jpg",
        ] {
            let mut record = sample_record();
            record.stored_path = stored.to_string();
            assert_eq!(record.resolve_path(root), PathBuf::new(), "{stored}");
            assert_eq!(record.resolve_path_checked(root), None, "{stored}");
        }
    }

    #[test]
    fn resolve_path_returns_stored_absolute_path_for_referenced() {
        let mut record = sample_record();
        record.location_kind = MediaLocationKind::Referenced;
        record.stored_path = r"D:\外部素材\clip.mp4".to_string();
        record.folder = r"D:\外部素材".to_string();
        record.file_name = "clip.mp4".to_string();
        record.kind = MediaKind::Video;

        assert_eq!(
            record.resolve_path(r"D:\Media\Library"),
            PathBuf::from(r"D:\外部素材\clip.mp4")
        );
    }
}
