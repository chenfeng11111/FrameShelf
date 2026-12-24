//! 浏览资源库媒体时的筛选与排序选项（对应旧版 `Models/MediaQuery.cs`）。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::media_location_kind::MediaLocationKind;

/// 媒体排序字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MediaSortField {
    /// 文件名（默认）。
    #[default]
    FileName,
    /// 文件大小。
    Size,
    /// 视频时长；非视频文件以及没有元数据的视频按零计算。
    Duration,
    /// 最后修改时间。
    LastWriteTime,
    /// 评分。
    Rating,
    /// 导入时间。
    ImportedAt,
    /// 打乱后的顺序；由 [`MediaQuery::random_seed`] 决定排列结果。
    Random,
}

impl MediaSortField {
    /// 返回规范文本：`fileName`、`size`、`duration`、`lastWriteTime`、`rating`、
    /// `importedAt`、`random`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FileName => "fileName",
            Self::Size => "size",
            Self::Duration => "duration",
            Self::LastWriteTime => "lastWriteTime",
            Self::Rating => "rating",
            Self::ImportedAt => "importedAt",
            Self::Random => "random",
        }
    }
}

impl FromStr for MediaSortField {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("fileName") || s.eq_ignore_ascii_case("file_name") {
            Ok(Self::FileName)
        } else if s.eq_ignore_ascii_case("size") {
            Ok(Self::Size)
        } else if s.eq_ignore_ascii_case("duration") {
            Ok(Self::Duration)
        } else if s.eq_ignore_ascii_case("lastWriteTime")
            || s.eq_ignore_ascii_case("last_write_time")
        {
            Ok(Self::LastWriteTime)
        } else if s.eq_ignore_ascii_case("rating") {
            Ok(Self::Rating)
        } else if s.eq_ignore_ascii_case("importedAt") || s.eq_ignore_ascii_case("imported_at") {
            Ok(Self::ImportedAt)
        } else if s.eq_ignore_ascii_case("random") {
            Ok(Self::Random)
        } else {
            Err(format!("invalid MediaSortField: {s}"))
        }
    }
}

impl std::fmt::Display for MediaSortField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 排序方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    /// 升序（默认）。
    #[default]
    Ascending,
    /// 降序。
    Descending,
}

impl SortDirection {
    /// 返回规范文本：`ascending`、`descending`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }
}

impl FromStr for SortDirection {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("ascending") {
            Ok(Self::Ascending)
        } else if s.eq_ignore_ascii_case("descending") {
            Ok(Self::Descending)
        } else {
            Err(format!("invalid SortDirection: {s}"))
        }
    }
}

impl std::fmt::Display for SortDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 选择多个标签的筛选器如何组合这些标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TagMatchMode {
    /// 媒体必须带有全部选中的标签（默认）。
    #[default]
    All,
    /// 媒体必须带有至少一个选中的标签。
    Any,
}

impl TagMatchMode {
    /// 返回规范文本：`all`、`any`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
        }
    }
}

impl FromStr for TagMatchMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("all") {
            Ok(Self::All)
        } else if s.eq_ignore_ascii_case("any") {
            Ok(Self::Any)
        } else {
            Err(format!("invalid TagMatchMode: {s}"))
        }
    }
}

impl std::fmt::Display for TagMatchMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 浏览资源库媒体时的筛选与排序选项。所有已设置的选项按 AND 组合。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaQuery {
    /// 把结果限制为资源库内文件或外部引用文件；`None` 表示两者都包含。
    pub location_kind: Option<MediaLocationKind>,
    /// 要显示的确切文件夹；必须与 [`Self::location_kind`] 一起使用。
    pub folder: Option<String>,
    /// 为 `true` 时包含 [`Self::folder`] 子文件夹中的媒体；为 `false` 时只精确匹配。
    pub include_subfolders: bool,
    /// 为 `true` 时只返回评分为 0 的媒体。
    pub unrated_only: bool,
    /// 设置后只返回评分大于或等于该值的媒体。
    pub min_rating: Option<i32>,
    /// 用于筛选的标签；为空表示不按标签筛选。
    pub tag_ids: Vec<i64>,
    /// 标签筛选组合方式；默认 `All`。
    pub tag_match: TagMatchMode,
    /// 与文件名匹配的子串，不区分大小写。
    pub search_text: Option<String>,
    /// 排序字段；默认 `FileName`。
    pub sort_field: MediaSortField,
    /// 排序方向；默认 `Ascending`。
    pub sort_direction: SortDirection,
    /// `Random` 随机顺序的种子；相同种子总是产生相同的顺序。
    pub random_seed: i32,
    /// 返回结果的最大条数；`None` 表示不限制（供分页/虚拟加载使用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// 跳过的结果条数；与 [`Self::limit`] 一起用于分页。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: usize,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

impl Default for MediaQuery {
    fn default() -> Self {
        Self {
            location_kind: None,
            folder: None,
            include_subfolders: false,
            unrated_only: false,
            min_rating: None,
            tag_ids: Vec::new(),
            tag_match: TagMatchMode::All,
            search_text: None,
            sort_field: MediaSortField::FileName,
            sort_direction: SortDirection::Ascending,
            random_seed: 0,
            limit: None,
            offset: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_query_matches_legacy_initializers() {
        let query = MediaQuery::default();
        assert_eq!(query.location_kind, None);
        assert_eq!(query.folder, None);
        assert!(!query.include_subfolders);
        assert!(!query.unrated_only);
        assert_eq!(query.min_rating, None);
        assert!(query.tag_ids.is_empty());
        assert_eq!(query.tag_match, TagMatchMode::All);
        assert_eq!(query.search_text, None);
        assert_eq!(query.sort_field, MediaSortField::FileName);
        assert_eq!(query.sort_direction, SortDirection::Ascending);
        assert_eq!(query.random_seed, 0);
        assert_eq!(query.limit, None);
        assert_eq!(query.offset, 0);
    }

    #[test]
    fn enum_text_round_trips() {
        for (field, text) in [
            (MediaSortField::FileName, "fileName"),
            (MediaSortField::Size, "size"),
            (MediaSortField::Duration, "duration"),
            (MediaSortField::LastWriteTime, "lastWriteTime"),
            (MediaSortField::Rating, "rating"),
            (MediaSortField::ImportedAt, "importedAt"),
            (MediaSortField::Random, "random"),
        ] {
            assert_eq!(field.as_str(), text);
            assert_eq!(text.parse::<MediaSortField>().unwrap(), field);
            assert_eq!(field.to_string(), text);
        }
        assert_eq!(
            "file_name".parse::<MediaSortField>().unwrap(),
            MediaSortField::FileName
        );
        assert!("bogus".parse::<MediaSortField>().is_err());

        for (direction, text) in [
            (SortDirection::Ascending, "ascending"),
            (SortDirection::Descending, "descending"),
        ] {
            assert_eq!(direction.as_str(), text);
            assert_eq!(text.parse::<SortDirection>().unwrap(), direction);
        }
        assert!("up".parse::<SortDirection>().is_err());

        for (mode, text) in [(TagMatchMode::All, "all"), (TagMatchMode::Any, "any")] {
            assert_eq!(mode.as_str(), text);
            assert_eq!(text.parse::<TagMatchMode>().unwrap(), mode);
        }
        assert!("none".parse::<TagMatchMode>().is_err());
    }

    #[test]
    fn serde_uses_camel_case_and_enum_text() {
        let query = MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some("旅行".to_string()),
            include_subfolders: true,
            unrated_only: false,
            min_rating: Some(3),
            tag_ids: vec![1, 2],
            tag_match: TagMatchMode::Any,
            search_text: Some("海边".to_string()),
            sort_field: MediaSortField::LastWriteTime,
            sort_direction: SortDirection::Descending,
            random_seed: 99,
            limit: None,
            offset: 0,
        };
        let value = serde_json::to_value(&query).unwrap();
        assert_eq!(
            value,
            json!({
                "locationKind": "library",
                "folder": "旅行",
                "includeSubfolders": true,
                "unratedOnly": false,
                "minRating": 3,
                "tagIds": [1, 2],
                "tagMatch": "any",
                "searchText": "海边",
                "sortField": "lastWriteTime",
                "sortDirection": "descending",
                "randomSeed": 99
            })
        );
        let back: MediaQuery = serde_json::from_value(value).unwrap();
        assert_eq!(back, query);
    }

    #[test]
    fn missing_fields_deserialize_with_defaults() {
        let query: MediaQuery = serde_json::from_str(r#"{ "unratedOnly": true }"#).unwrap();
        assert!(query.unrated_only);
        assert_eq!(query.tag_match, TagMatchMode::All);
        assert_eq!(query.sort_field, MediaSortField::FileName);
        assert_eq!(query.sort_direction, SortDirection::Ascending);
        assert!(query.tag_ids.is_empty());
        assert_eq!(query.location_kind, None);
    }
}
