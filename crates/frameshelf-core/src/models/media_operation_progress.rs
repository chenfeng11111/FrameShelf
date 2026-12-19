//! 批量媒体操作进度（对应旧版 `Models/MediaOperationProgress.cs`）。

use serde::{Deserialize, Serialize};

/// 遍历媒体文件列表的批量操作的进度。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaOperationProgress {
    /// 该操作被要求处理的文件数。
    pub total: i32,
    /// 目前已处理的文件数，包括跳过和失败的文件。
    pub completed: i32,
}

impl MediaOperationProgress {
    /// 创建进度快照。
    pub const fn new(total: i32, completed: i32) -> Self {
        Self { total, completed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_and_constructor() {
        let default = MediaOperationProgress::default();
        assert_eq!(
            default,
            MediaOperationProgress {
                total: 0,
                completed: 0
            }
        );
        let progress = MediaOperationProgress::new(10, 4);
        assert_eq!(progress.total, 10);
        assert_eq!(progress.completed, 4);
    }

    #[test]
    fn serializes_camel_case() {
        let progress = MediaOperationProgress::new(10, 4);
        let value = serde_json::to_value(&progress).unwrap();
        assert_eq!(value, json!({ "total": 10, "completed": 4 }));
        let back: MediaOperationProgress = serde_json::from_value(value).unwrap();
        assert_eq!(back, progress);
    }
}
