//! 移动媒体项的结果（对应旧版 `Models/MoveResult.cs`）。

use serde::{Deserialize, Serialize};

/// 把媒体移动到另一个资源库文件夹的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MoveResult {
    /// 已移动并已更新记录的文件数。
    pub moved_count: i32,
    /// 因为属于外部引用文件、或已经位于目标文件夹而保持原位的项数。
    pub skipped_count: i32,
    /// 移动失败的项数。
    pub failed_count: i32,
    /// 逐个失败项的错误信息。
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_is_empty() {
        let result = MoveResult::default();
        assert_eq!(result.moved_count, 0);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());
    }

    #[test]
    fn serializes_camel_case_and_round_trips() {
        let result = MoveResult {
            moved_count: 2,
            skipped_count: 1,
            failed_count: 1,
            errors: vec!["b.jpg：无法访问".to_string()],
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(
            value,
            json!({
                "movedCount": 2,
                "skippedCount": 1,
                "failedCount": 1,
                "errors": ["b.jpg：无法访问"]
            })
        );
        let back: MoveResult = serde_json::from_value(value).unwrap();
        assert_eq!(back, result);

        let missing: MoveResult = serde_json::from_str("{}").unwrap();
        assert_eq!(missing, MoveResult::default());
    }
}
