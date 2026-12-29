use std::cmp::Ordering;

use crate::models::{DuplicateCandidate, MediaLocationKind};

/// 弹窗建议保留的组内成员：文件最大的那个，因为重新编码过的副本通常比原始文件小。大小相同时
/// 优先资源库内的副本而非外部引用，其次优先更早导入的那个，以保证选择稳定；最后按 id 升序。
///
/// 旧版在组为空时抛 `ArgumentException`；这里返回 `None`。
pub fn pick_suggested_keep(group: &[DuplicateCandidate]) -> Option<&DuplicateCandidate> {
    pick_keep_index(group, 0..group.len()).map(|index| &group[index])
}

pub(super) fn pick_keep_index(
    candidates: &[DuplicateCandidate],
    indices: impl IntoIterator<Item = usize>,
) -> Option<usize> {
    let mut iterator = indices.into_iter();
    let mut best = iterator.next()?;

    for index in iterator {
        if compare_keep_priority(&candidates[index], &candidates[best]) == Ordering::Less {
            best = index;
        }
    }

    Some(best)
}

/// 返回建议保留的优先顺序：`Less` 表示左侧更应保留。
///
/// 对应旧版 `OrderByDescending(SizeBytes).ThenBy(LocationKind == Referenced ? 1 : 0)
/// .ThenBy(ImportedAt).ThenBy(Id)`；完全相等时保留原先排在前面的元素。
fn compare_keep_priority(left: &DuplicateCandidate, right: &DuplicateCandidate) -> Ordering {
    right
        .record
        .size_bytes
        .cmp(&left.record.size_bytes)
        .then_with(|| location_rank(left).cmp(&location_rank(right)))
        .then_with(|| compare_imported_at(&left.record.imported_at, &right.record.imported_at))
        .then_with(|| left.record.id.cmp(&right.record.id))
}

fn location_rank(candidate: &DuplicateCandidate) -> u8 {
    match candidate.record.location_kind {
        MediaLocationKind::Library => 0,
        MediaLocationKind::Referenced => 1,
    }
}

/// 比较两个 RFC 3339 时间戳表示的瞬时时刻（早者在前）。
///
/// 旧版字段为 `DateTimeOffset`，可直接按时间比较；Rust 侧保留 RFC 3339 文本，因此这里解析
/// 日期、时间、小数秒与偏移量后比较 UTC 时刻。无法解析的字符串退回按字符串序数比较。
fn compare_imported_at(left: &str, right: &str) -> Ordering {
    match (parse_timestamp(left), parse_timestamp(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => left.cmp(right),
    }
}

/// 解析 RFC 3339 时间戳为 `(UTC 秒, 纳秒)`。
fn parse_timestamp(text: &str) -> Option<(i64, u32)> {
    let bytes = text.as_bytes();

    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }

    let year = parse_ascii_digits(bytes, 0, 4)? as i64;
    let month = parse_ascii_digits(bytes, 5, 2)?;
    let day = parse_ascii_digits(bytes, 8, 2)?;
    let hour = parse_ascii_digits(bytes, 11, 2)?;
    let minute = parse_ascii_digits(bytes, 14, 2)?;
    let second = parse_ascii_digits(bytes, 17, 2)?;

    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }

    let mut index = 19;
    let mut nanos = 0_u32;

    if let Some(&byte) = bytes.get(index)
        && (byte == b'.' || byte == b',')
    {
        index += 1;
        let start = index;
        let mut scale = 100_000_000_u32;

        while let Some(&digit) = bytes.get(index) {
            if !digit.is_ascii_digit() {
                break;
            }

            if scale > 0 {
                nanos += u32::from(digit - b'0') * scale;
                scale /= 10;
            }

            index += 1;
        }

        if index == start {
            return None;
        }
    }

    let offset_seconds = match bytes.get(index).copied() {
        Some(b'Z') | Some(b'z') => {
            index += 1;

            if index != bytes.len() {
                return None;
            }

            0_i64
        }
        Some(sign) if sign == b'+' || sign == b'-' => {
            index += 1;
            let hours = parse_ascii_digits(bytes, index, 2)?;
            index += 2;

            if bytes.get(index) != Some(&b':') {
                return None;
            }

            index += 1;
            let minutes = parse_ascii_digits(bytes, index, 2)?;
            index += 2;

            if index != bytes.len() || hours > 23 || minutes > 59 {
                return None;
            }

            let sign = if sign == b'+' { 1_i64 } else { -1_i64 };
            sign * (i64::from(hours) * 3600 + i64::from(minutes) * 60)
        }
        _ => return None,
    };

    let days = days_from_civil(year, month, day);
    let seconds_of_day = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    let utc_seconds = days * 86_400 + seconds_of_day - offset_seconds;

    Some((utc_seconds, nanos))
}

fn parse_ascii_digits(bytes: &[u8], start: usize, length: usize) -> Option<u32> {
    let slice = bytes.get(start..start.checked_add(length)?)?;
    let mut value = 0_u32;

    for &byte in slice {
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
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

/// 公历日期到 1970-01-01 起的天数（Howard Hinnant 算法，支持 0000–9999 年）。
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day = i64::from(day);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era - 719_468
}
