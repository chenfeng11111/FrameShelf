//! 面向用户的三段式版本号（`major.minor.patch`，例如 `1.0.0`、`1.1.0`）。
//!
//! 版本号唯一来源是 `Cargo.toml` 的 workspace 版本；发布 tag
//! （`v1.0.0`）、更新清单和界面展示统一使用本模块。
//!
//! 本 crate 不依赖任何第三方库，供 `frameshelf-core`、`frameshelf-update`
//! 等各层共用，避免更新链路为了一个版本类型依赖整个领域层。

use std::fmt;
use std::str::FromStr;

/// 三段式版本号：`major.minor.patch`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// 从 Cargo 的三段式版本（`1.0.0`）解析。
    pub fn from_cargo_version(version: &str) -> Result<Self, String> {
        version.parse()
    }

    /// 供 Cargo / 资源文件使用的小段版本字符串（与展示版本一致）。
    pub fn to_cargo_version(self) -> String {
        self.to_string()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let text = input.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let mut parts = text.split('.');
        let major = parts.next().unwrap_or("");
        let minor = parts.next().unwrap_or("");
        let patch = parts.next().unwrap_or("");
        let invalid = || format!("无效版本号（应为 major.minor.patch）: {input}");
        if major.is_empty() || minor.is_empty() || patch.is_empty() || parts.next().is_some() {
            return Err(invalid());
        }
        Ok(Self {
            major: major.parse::<u64>().map_err(|_| invalid())?,
            minor: minor.parse::<u64>().map_err(|_| invalid())?,
            patch: patch.parse::<u64>().map_err(|_| invalid())?,
        })
    }
}

/// 当前应用的三段式版本号（来自 `Cargo.toml` 的 workspace 版本）。
///
/// 本 crate 与其他 workspace 成员共用同一个 workspace 版本，因此这里的
/// `CARGO_PKG_VERSION` 与应用版本一致。
pub fn current_version() -> Version {
    Version::from_cargo_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be a valid version")
}

/// 当前应用的展示版本字符串，例如 `1.0.0`。
pub fn current_version_text() -> String {
    current_version().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_three_part_versions_and_orders_numerically() {
        let v1_0_0: Version = "1.0.0".parse().unwrap();
        let v1_0_2: Version = "v1.0.2".parse().unwrap();
        let v1_10_0: Version = "1.10.0".parse().unwrap();
        assert_eq!(v1_0_0, Version::new(1, 0, 0));
        assert_eq!(v1_0_2, Version::new(1, 0, 2));
        assert_eq!(v1_10_0.to_string(), "1.10.0");
        assert!(v1_0_0 < v1_0_2);
        assert!(v1_0_2 < v1_10_0);
        assert!("1.0".parse::<Version>().is_err());
        assert!("1.0.0.0".parse::<Version>().is_err());
        assert!("1".parse::<Version>().is_err());
        assert!("a.b.c".parse::<Version>().is_err());
    }

    #[test]
    fn cargo_version_matches_display() {
        let v = Version::from_cargo_version("1.0.0").unwrap();
        assert_eq!(v, Version::new(1, 0, 0));
        assert_eq!(v.to_cargo_version(), "1.0.0");
        assert_eq!(current_version_text(), env!("CARGO_PKG_VERSION"));
    }
}
