//! 顶层文件夹排序状态（对应旧版 `Models/FolderOrderState.cs`）。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// 资源库文件夹树中顶层文件夹的排序方式。
///
/// 数据库 `library_info` 的 `folder_sort_mode` 键存文本 `name` / `manual`
/// （读取时仅 `manual` 不区分大小写视为手动排序，其它值视为 `name`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FolderSortMode {
    /// 每一层级都按名称排序（自然排序，与 Windows 资源管理器一致；数据库值 `name`）。
    #[default]
    Name,
    /// 顶层文件夹按用户通过「置顶」记录下来的手动顺序排列；更深层级仍按名称排序
    /// （数据库值 `manual`）。
    Manual,
}

impl FolderSortMode {
    /// 返回数据库存储文本：`name`、`manual`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Manual => "manual",
        }
    }
}

impl FromStr for FolderSortMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("name") {
            Ok(Self::Name)
        } else if s.eq_ignore_ascii_case("manual") {
            Ok(Self::Manual)
        } else {
            Err(format!("invalid FolderSortMode: {s}"))
        }
    }
}

impl std::fmt::Display for FolderSortMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 单个资源库的文件夹呈现设置：排序方式，加上已记录的顶层资源库文件夹手动顺序
/// （相对路径，排在前面的文件夹在前）。
///
/// 显示名称排序时仍会保留该手动顺序，因此切换到「按名称排序」再切回即可恢复。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FolderOrderState {
    /// 顶层文件夹排序方式；默认 [`FolderSortMode::Name`]。
    pub mode: FolderSortMode,
    /// 已记录的顶层文件夹手动顺序（相对路径）。
    pub folders: Vec<String>,
}

impl FolderOrderState {
    /// 未记录任何手动位置的名称排序（旧版静态属性 `FolderOrderState.Default`）。
    pub fn new_default() -> Self {
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn folder_sort_mode_text_mapping_round_trips() {
        assert_eq!(FolderSortMode::Name.as_str(), "name");
        assert_eq!(FolderSortMode::Manual.as_str(), "manual");
        assert_eq!(
            "name".parse::<FolderSortMode>().unwrap(),
            FolderSortMode::Name
        );
        assert_eq!(
            "MANUAL".parse::<FolderSortMode>().unwrap(),
            FolderSortMode::Manual
        );
        assert_eq!(FolderSortMode::Manual.to_string(), "manual");
        assert!("recent".parse::<FolderSortMode>().is_err());
        assert_eq!(FolderSortMode::default(), FolderSortMode::Name);
    }

    #[test]
    fn default_state_is_name_sorted_with_no_folders() {
        let state = FolderOrderState::default();
        assert_eq!(state.mode, FolderSortMode::Name);
        assert!(state.folders.is_empty());
        assert_eq!(state, FolderOrderState::new_default());
    }

    #[test]
    fn serde_round_trips_camel_case() {
        let state = FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: vec!["旅行".to_string(), "照片".to_string()],
        };
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(
            value,
            json!({
                "mode": "manual",
                "folders": ["旅行", "照片"]
            })
        );
        let back: FolderOrderState = serde_json::from_value(value).unwrap();
        assert_eq!(back, state);

        let missing: FolderOrderState = serde_json::from_str("{}").unwrap();
        assert_eq!(missing, FolderOrderState::default());
    }
}
