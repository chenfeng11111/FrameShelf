//! 媒体类型（对应旧版 `Models/MediaKind.cs`）。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// 媒体类型。数据库 `media.kind` 存整数：`0` = 图片，`1` = 视频。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    /// 图片（数据库值 `0`）。
    #[default]
    Image,
    /// 视频（数据库值 `1`）。
    Video,
}

impl MediaKind {
    /// 返回与 serde / 数据库习惯一致的规范文本：`image`、`video`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
        }
    }
}

impl FromStr for MediaKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("image") {
            Ok(Self::Image)
        } else if s.eq_ignore_ascii_case("video") {
            Ok(Self::Video)
        } else {
            Err(format!("invalid MediaKind: {s}"))
        }
    }
}

impl std::fmt::Display for MediaKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_mapping_round_trips() {
        for kind in [MediaKind::Image, MediaKind::Video] {
            assert_eq!(kind.as_str().parse::<MediaKind>().unwrap(), kind);
            assert_eq!(kind.to_string(), kind.as_str());
        }
        assert_eq!("image".parse::<MediaKind>().unwrap(), MediaKind::Image);
        assert_eq!("VIDEO".parse::<MediaKind>().unwrap(), MediaKind::Video);
        assert!("audio".parse::<MediaKind>().is_err());
        assert!("".parse::<MediaKind>().is_err());
    }

    #[test]
    fn serde_round_trips_canonical_text() {
        assert_eq!(
            serde_json::to_string(&MediaKind::Image).unwrap(),
            r#""image""#
        );
        assert_eq!(
            serde_json::to_string(&MediaKind::Video).unwrap(),
            r#""video""#
        );
        assert_eq!(
            serde_json::from_str::<MediaKind>(r#""image""#).unwrap(),
            MediaKind::Image
        );
        assert_eq!(
            serde_json::from_str::<MediaKind>(r#""video""#).unwrap(),
            MediaKind::Video
        );
        assert!(serde_json::from_str::<MediaKind>(r#""other""#).is_err());
    }

    #[test]
    fn default_matches_zero_variant() {
        assert_eq!(MediaKind::default(), MediaKind::Image);
    }
}
