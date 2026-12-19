//! 标签模型（对应旧版 `Models/Tag.cs`）。

use serde::{Deserialize, Serialize};

/// 在标签管理器中创建的标签，附带带有该标签的媒体项数量，以及它列在哪个分组
/// （未分组时为 `None`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Tag {
    /// 标签 id。
    pub id: i64,
    /// 标签名称。
    pub name: String,
    /// 带有该标签的媒体项数量。
    pub media_count: i32,
    /// 所属标签分组 id；未分组时为 `None`（旧版未标 WhenWritingNull，会写出 `null`）。
    pub group_id: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_camel_case_and_null_group_id() {
        let tag = Tag {
            id: 3,
            name: "旅行".to_string(),
            media_count: 2,
            group_id: None,
        };
        let value = serde_json::to_value(&tag).unwrap();
        assert_eq!(
            value,
            json!({
                "id": 3,
                "name": "旅行",
                "mediaCount": 2,
                "groupId": null
            })
        );
        let back: Tag = serde_json::from_value(value).unwrap();
        assert_eq!(back, tag);

        let grouped = Tag {
            id: 4,
            name: "精选".to_string(),
            media_count: 1,
            group_id: Some(9),
        };
        let value = serde_json::to_value(&grouped).unwrap();
        assert_eq!(value["groupId"], json!(9));
        let back: Tag = serde_json::from_value(value).unwrap();
        assert_eq!(back, grouped);
    }

    #[test]
    fn default_is_empty_tag() {
        let tag = Tag::default();
        assert_eq!(tag.id, 0);
        assert_eq!(tag.name, "");
        assert_eq!(tag.media_count, 0);
        assert_eq!(tag.group_id, None);
    }
}
