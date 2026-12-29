use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 把时刻向下截断到整秒后，返回自 Unix 纪元起的秒数。
#[cfg(test)]
pub(super) fn epoch_second_floor(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);

            if duration.subsec_nanos() == 0 {
                -seconds
            } else {
                -seconds - 1
            }
        }
    }
}

/// 解析旧版 UTC `"O"` 格式（也兼容带 `Z` 或 `±HH:MM` 偏移的 ISO 8601 文本）为时刻。
pub(super) fn parse_timestamp(text: &str) -> Option<SystemTime> {
    let trimmed = text.trim();
    let bytes = trimmed.as_bytes();

    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }

    let year = i64::from(parse_digits(&bytes[0..4])?);
    let month = parse_digits(&bytes[5..7])?;
    let day = parse_digits(&bytes[8..10])?;
    let hour = parse_digits(&bytes[11..13])?;
    let minute = parse_digits(&bytes[14..16])?;
    let second = parse_digits(&bytes[17..19])?;

    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut index = 19;
    let mut nanos = 0u32;

    if index < bytes.len() && matches!(bytes[index], b'.' | b',') {
        index += 1;
        let start = index;
        let mut factor = 100_000_000u32;

        while index < bytes.len() && bytes[index].is_ascii_digit() {
            if factor > 0 {
                nanos += u32::from(bytes[index] - b'0') * factor;
                factor /= 10;
            }
            index += 1;
        }

        if index == start {
            return None;
        }
    }

    let mut offset_seconds: i64 = 0;

    if index < bytes.len() {
        match bytes[index] {
            b'Z' | b'z' => {
                index += 1;
            }
            sign @ (b'+' | b'-') => {
                let direction = if sign == b'+' { 1 } else { -1 };
                index += 1;

                if index + 2 > bytes.len() {
                    return None;
                }

                let offset_hour = parse_digits(&bytes[index..index + 2])?;
                index += 2;

                if index < bytes.len() && bytes[index] == b':' {
                    index += 1;
                }

                let offset_minute = if index == bytes.len() {
                    0
                } else if index + 2 <= bytes.len() {
                    let value = parse_digits(&bytes[index..index + 2])?;
                    index += 2;
                    value
                } else {
                    return None;
                };

                if offset_hour > 23 || offset_minute > 59 {
                    return None;
                }

                offset_seconds = i64::from(direction)
                    * (i64::from(offset_hour) * 3_600 + i64::from(offset_minute) * 60);
            }
            _ => return None,
        }
    }

    if index != bytes.len() {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let total_seconds = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second))?
        .checked_sub(offset_seconds)?;

    system_time_from_parts(total_seconds, nanos)
}

fn parse_digits(bytes: &[u8]) -> Option<u32> {
    let mut value = 0u32;

    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(byte - b'0');
    }

    Some(value)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn system_time_from_parts(seconds: i64, nanos: u32) -> Option<SystemTime> {
    if seconds >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(u64::try_from(seconds).ok()?, nanos))
    } else {
        let absolute_seconds = seconds.unsigned_abs();

        if nanos == 0 {
            UNIX_EPOCH.checked_sub(Duration::from_secs(absolute_seconds))
        } else {
            UNIX_EPOCH.checked_sub(Duration::new(
                absolute_seconds.checked_sub(1)?,
                1_000_000_000 - nanos,
            ))
        }
    }
}

/// 把公历 `(年, 月, 日)` 转换为自 1970-01-01 起的天数（Howard Hinnant 算法）。
pub(super) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u64;
    let month_piece = if month > 2 { month - 3 } else { month + 9 } as u64;
    let day_of_year = (153 * month_piece + 2) / 5 + u64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era as i64 - 719_468
}
