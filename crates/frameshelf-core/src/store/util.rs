//! 存储层共享的小工具：LIKE 转义、名称校验、数据库枚举整数转换与时间戳文本。

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::Error;
use crate::error::Result;
use crate::models::MediaKind;

/// 单条语句允许绑定的最大参数个数（与旧版 `MaxParametersPerStatement` 一致）。
pub(crate) const MAX_PARAMETERS_PER_STATEMENT: usize = 900;

/// 转义 SQL `LIKE ... ESCAPE '\'` 模式中的反斜杠、`%` 与 `_`。
pub(crate) fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// 媒体类型到数据库整数（`0` = 图片，`1` = 视频）。
pub(crate) fn media_kind_to_db_int(kind: MediaKind) -> i64 {
    match kind {
        MediaKind::Image => 0,
        MediaKind::Video => 1,
    }
}

/// 数据库整数到媒体类型；只接受 `0` 与 `1`。
pub(crate) fn media_kind_from_db_int(value: i64) -> std::result::Result<MediaKind, String> {
    match value {
        0 => Ok(MediaKind::Image),
        1 => Ok(MediaKind::Video),
        _ => Err(format!("invalid MediaKind integer: {value}")),
    }
}

/// 判断 SQLite 错误是否为约束违反（旧版 `SqliteErrorCode == 19`）。
pub(crate) fn is_constraint_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(inner, _)
            if inner.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

/// 校验并规范化标签名称（去首尾空白、非空、≤ 50 字符）。
pub(crate) fn normalize_tag_name(name: &str) -> Result<String> {
    normalize_name(name, "标签名称不能为空。", "标签名称不能超过 50 个字符。")
}

/// 校验并规范化标签分组名称（去首尾空白、非空、≤ 50 字符）。
pub(crate) fn normalize_tag_group_name(name: &str) -> Result<String> {
    normalize_name(name, "分组名称不能为空。", "分组名称不能超过 50 个字符。")
}

fn normalize_name(name: &str, empty_message: &str, too_long_message: &str) -> Result<String> {
    let normalized = name.trim();

    if normalized.is_empty() {
        return Err(Error::Invalid(empty_message.to_string()));
    }

    if normalized.chars().count() > 50 {
        return Err(Error::Invalid(too_long_message.to_string()));
    }

    Ok(normalized.to_string())
}

/// 判断时间戳文本是否为旧版默认值（`DateTimeOffset` 默认 `0001-01-01`；Rust 模型默认为空串）。
pub(crate) fn is_default_timestamp(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.is_empty() || trimmed.starts_with("0001-01-01")
}

/// 生成当前 UTC 时间，格式与旧版 `DateTimeOffset.UtcNow.ToUniversalTime().ToString("O")` 一致：
/// `yyyy-MM-ddTHH:mm:ss.fffffff+00:00`。
pub(crate) fn format_utc_now() -> String {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    let total_seconds = duration.as_secs();
    let days_since_epoch = (total_seconds / 86_400) as i64;
    let seconds_of_day = total_seconds % 86_400;
    let (year, month, day) = civil_from_days(days_since_epoch);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    let fraction = duration.subsec_nanos() / 100;

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction:07}+00:00")
}

/// 把自 1970-01-01 起的天数转换为公历 `(year, month, day)`（Howard Hinnant 算法）。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_piece = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_piece + 2) / 5 + 1) as u32;
    let month = if month_piece < 10 {
        month_piece + 3
    } else {
        month_piece - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };

    (year, month, day)
}

/// 把数据库中的 `FolderSortMode` 名称（`manual` 不区分大小写）映射为枚举。
pub(crate) fn folder_sort_mode_from_text(value: Option<&str>) -> crate::models::FolderSortMode {
    match value {
        Some(text) if text.eq_ignore_ascii_case("manual") => crate::models::FolderSortMode::Manual,
        _ => crate::models::FolderSortMode::Name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_like_escapes_backslash_percent_and_underscore() {
        assert_eq!(escape_like(r"100%_a\b"), r"100\%\_a\\b");
    }

    #[test]
    fn format_utc_now_matches_dotnet_roundtrip_shape() {
        let now = format_utc_now();
        assert_eq!(now.len(), 33, "unexpected timestamp: {now}");
        assert_eq!(&now[4..5], "-");
        assert_eq!(&now[7..8], "-");
        assert_eq!(&now[10..11], "T");
        assert_eq!(&now[19..20], ".");
        assert!(now.ends_with("+00:00"));
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
    }
}
