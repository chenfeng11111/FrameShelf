//! 面向用户的两位式版本号（`major.minor`，例如 `1.0`、`1.1`、`1.10`）。
//!
//! Cargo 内部仍使用三段式 SemVer（`1.0.0`），patch 固定为 0；发布 tag、
//! 更新清单和界面展示统一使用本模块的两段式版本。

use std::fmt;
use std::str::FromStr;

/// 两位式版本号：`major.minor`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
}

impl Version {
    pub const fn new(major: u64, minor: u64) -> Self {
        Self { major, minor }
    }

    /// 从 Cargo 的三段式版本（`1.0.0`）取 `major.minor`。
    pub fn from_cargo_version(version: &str) -> Result<Self, String> {
        let mut parts = version.trim().split('.');
        let major = parts
            .next()
            .ok_or_else(|| format!("无效版本号: {version}"))?
            .parse::<u64>()
            .map_err(|_| format!("无效版本号: {version}"))?;
        let minor = parts
            .next()
            .ok_or_else(|| format!("无效版本号: {version}"))?
            .parse::<u64>()
            .map_err(|_| format!("无效版本号: {version}"))?;
        for extra in parts {
            extra
                .parse::<u64>()
                .map_err(|_| format!("无效版本号: {version}"))?;
        }
        Ok(Self { major, minor })
    }

    /// 供 Cargo 使用的三段式版本（patch 固定为 0）。
    pub fn to_cargo_version(self) -> String {
        format!("{}.{}.0", self.major, self.minor)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let text = input.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (major, minor) = text
            .split_once('.')
            .ok_or_else(|| format!("无效版本号（应为 major.minor）: {input}"))?;
        if major.is_empty() || minor.is_empty() || minor.contains('.') {
            return Err(format!("无效版本号（应为 major.minor）: {input}"));
        }
        let major = major
            .parse::<u64>()
            .map_err(|_| format!("无效版本号（应为 major.minor）: {input}"))?;
        let minor = minor
            .parse::<u64>()
            .map_err(|_| format!("无效版本号（应为 major.minor）: {input}"))?;
        Ok(Self { major, minor })
    }
}

/// 当前应用的两位式版本号（来自 `Cargo.toml` 的 workspace 版本）。
pub fn current_version() -> Version {
    Version::from_cargo_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be a valid version")
}

/// 当前应用的展示版本字符串，例如 `1.0`。
pub fn current_version_text() -> String {
    current_version().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_part_versions_and_orders_numerically() {
        let v1_0: Version = "1.0".parse().unwrap();
        let v1_2: Version = "v1.2".parse().unwrap();
        let v1_10: Version = "1.10".parse().unwrap();
        assert_eq!(v1_0, Version::new(1, 0));
        assert_eq!(v1_2, Version::new(1, 2));
        assert_eq!(v1_10.to_string(), "1.10");
        assert!(v1_0 < v1_2);
        assert!(v1_2 < v1_10);
        assert!("1.0.0".parse::<Version>().is_err());
        assert!("1".parse::<Version>().is_err());
        assert!("a.b".parse::<Version>().is_err());
    }

    #[test]
    fn cargo_version_maps_to_two_part_display() {
        let v = Version::from_cargo_version("1.0.0").unwrap();
        assert_eq!(v, Version::new(1, 0));
        assert_eq!(v.to_cargo_version(), "1.0.0");
        assert_eq!(current_version_text(), "1.0");
    }
}
