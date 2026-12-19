//! 标签分组模型（对应旧版 `Models/TagGroup.cs`）。

use serde::{Deserialize, Serialize};

/// 在标签管理器中创建的分组。
///
/// 分组只是整理标签字典，让管理标签或为媒体添加标签时更容易找到；
/// 分组不会影响筛选，也不会影响媒体项的标签。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TagGroup {
    /// 分组 id。
    pub id: i64,
    /// 分组名称。
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_camel_case_and_round_trips() {
        let group = TagGroup {
            id: 2,
            name: "地点".to_string(),
        };
        let value = serde_json::to_value(&group).unwrap();
        assert_eq!(value, json!({ "id": 2, "name": "地点" }));
        let back: TagGroup = serde_json::from_value(value).unwrap();
        assert_eq!(back, group);

        let missing: TagGroup = serde_json::from_str(r#"{ "name": "状态" }"#).unwrap();
        assert_eq!(missing.id, 0);
        assert_eq!(missing.name, "状态");
    }

    #[test]
    fn default_is_empty_group() {
        let group = TagGroup::default();
        assert_eq!(group.id, 0);
        assert_eq!(group.name, "");
    }
}
