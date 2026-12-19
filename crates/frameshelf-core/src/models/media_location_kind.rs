//! 媒体文件相对于所属资源库的存放位置（对应旧版 `Models/MediaLocationKind.cs`）。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// 媒体文件相对于其所属资源库的存放位置。
///
/// 数据库 `media.location_kind` 实际存整数：`0` = [`MediaLocationKind::Library`]，
/// `1` = [`MediaLocationKind::Referenced`]（`CHECK (location_kind IN (0, 1))`）。
/// 这里的 [`as_str`](Self::as_str) 返回用于 serde 与协议层的规范文本
/// `library` / `referenced`，不改变数据库列契约。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MediaLocationKind {
    /// 文件存放在资源库文件夹内；其路径相对于资源库根目录（数据库值 `0`）。
    #[default]
    Library,
    /// 文件保留在原位置；其路径为绝对路径（数据库值 `1`）。
    Referenced,
}

impl MediaLocationKind {
    /// 返回规范文本：`library`、`referenced`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Referenced => "referenced",
        }
    }

    /// 返回数据库 `media.location_kind` 使用的整数值（`0` / `1`）。
    pub const fn as_db_int(self) -> i64 {
        match self {
            Self::Library => 0,
            Self::Referenced => 1,
        }
    }

    /// 从数据库整数值还原；只接受 `0` 与 `1`。
    pub fn from_db_int(value: i64) -> Result<Self, String> {
        match value {
            0 => Ok(Self::Library),
            1 => Ok(Self::Referenced),
            _ => Err(format!("invalid MediaLocationKind integer: {value}")),
        }
    }
}

impl FromStr for MediaLocationKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("library") {
            Ok(Self::Library)
        } else if s.eq_ignore_ascii_case("referenced") {
            Ok(Self::Referenced)
        } else {
            Err(format!("invalid MediaLocationKind: {s}"))
        }
    }
}

impl std::fmt::Display for MediaLocationKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_mapping_round_trips() {
        for kind in [MediaLocationKind::Library, MediaLocationKind::Referenced] {
            assert_eq!(kind.as_str().parse::<MediaLocationKind>().unwrap(), kind);
            assert_eq!(kind.to_string(), kind.as_str());
        }
        assert_eq!(
            "library".parse::<MediaLocationKind>().unwrap(),
            MediaLocationKind::Library
        );
        assert_eq!(
            "REFERENCED".parse::<MediaLocationKind>().unwrap(),
            MediaLocationKind::Referenced
        );
        assert!("external".parse::<MediaLocationKind>().is_err());
    }

    #[test]
    fn database_integer_mapping_matches_schema() {
        assert_eq!(MediaLocationKind::Library.as_db_int(), 0);
        assert_eq!(MediaLocationKind::Referenced.as_db_int(), 1);
        assert_eq!(
            MediaLocationKind::from_db_int(0).unwrap(),
            MediaLocationKind::Library
        );
        assert_eq!(
            MediaLocationKind::from_db_int(1).unwrap(),
            MediaLocationKind::Referenced
        );
        assert!(MediaLocationKind::from_db_int(2).is_err());
        assert!(MediaLocationKind::from_db_int(-1).is_err());
    }

    #[test]
    fn serde_round_trips_canonical_text() {
        assert_eq!(
            serde_json::to_string(&MediaLocationKind::Library).unwrap(),
            r#""library""#
        );
        assert_eq!(
            serde_json::to_string(&MediaLocationKind::Referenced).unwrap(),
            r#""referenced""#
        );
        assert_eq!(
            serde_json::from_str::<MediaLocationKind>(r#""library""#).unwrap(),
            MediaLocationKind::Library
        );
        assert_eq!(
            serde_json::from_str::<MediaLocationKind>(r#""referenced""#).unwrap(),
            MediaLocationKind::Referenced
        );
        assert!(serde_json::from_str::<MediaLocationKind>(r#""other""#).is_err());
    }

    #[test]
    fn default_matches_zero_variant() {
        assert_eq!(MediaLocationKind::default(), MediaLocationKind::Library);
    }
}
