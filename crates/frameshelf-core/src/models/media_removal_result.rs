//! 移出媒体项的结果（对应旧版 `Models/MediaRemovalResult.cs`）。

use serde::{Deserialize, Serialize};

/// 从磁盘删除媒体项的文件、以便移除其记录的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaRemovalResult {
    /// 记录可以被移除的 id：文件刚刚被删除、此前已不在磁盘上，或者该媒体项是外部引用
    /// （外部引用的文件永远不会被改动）。
    pub removable_ids: Vec<i64>,
    /// 无法删除的文件，格式为「文件名：原因」；这些文件的记录会保留。
    pub failures: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_is_empty() {
        let result = MediaRemovalResult::default();
        assert!(result.removable_ids.is_empty());
        assert!(result.failures.is_empty());
    }

    #[test]
    fn serializes_camel_case_and_round_trips() {
        let result = MediaRemovalResult {
            removable_ids: vec![1, 2, 3],
            failures: vec!["a.jpg：文件被占用".to_string()],
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(
            value,
            json!({
                "removableIds": [1, 2, 3],
                "failures": ["a.jpg：文件被占用"]
            })
        );
        let back: MediaRemovalResult = serde_json::from_value(value).unwrap();
        assert_eq!(back, result);

        let missing: MediaRemovalResult = serde_json::from_str("{}").unwrap();
        assert_eq!(missing, MediaRemovalResult::default());
    }
}
