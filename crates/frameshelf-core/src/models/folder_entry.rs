//! 文件夹计数条目（对应旧版 `Models/FolderEntry.cs`）。

use serde::{Deserialize, Serialize};

use super::media_location_kind::MediaLocationKind;

/// 直接存放在某个文件夹中的媒体项数量，用于构建文件夹树。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    /// 文件夹所属的媒体位置类型。
    pub location_kind: MediaLocationKind,
    /// 文件夹路径（库内为相对路径，外部引用为绝对路径）。
    pub folder: String,
    /// 直接存放在该文件夹中的媒体项数量。
    pub count: i32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_camel_case_fields() {
        let entry = FolderEntry {
            location_kind: MediaLocationKind::Library,
            folder: r"旅行\2024".to_string(),
            count: 5,
        };
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            value,
            json!({
                "locationKind": "library",
                "folder": r"旅行\2024",
                "count": 5
            })
        );
        let back: FolderEntry = serde_json::from_value(value).unwrap();
        assert_eq!(back, entry);

        let referenced = FolderEntry {
            location_kind: MediaLocationKind::Referenced,
            folder: r"D:\外部素材".to_string(),
            count: 1,
        };
        let value = serde_json::to_value(&referenced).unwrap();
        assert_eq!(value["locationKind"], json!("referenced"));
    }
}
