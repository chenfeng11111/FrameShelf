//! 媒体卡片和详情面板共用的格式化辅助方法。
//!
//! 所有数值均按不随区域变化的格式输出，与旧版使用 `CultureInfo.InvariantCulture` 一致。

use std::time::Duration;

/// 表示未知值或不可用值的破折号。
const DASH: &str = "—";

/// 本地日期时间分量。
///
/// 旧版 `FormatTimestamp` 接收 `DateTimeOffset` 并在内部调用 `ToLocalTime()`。核心规则只依赖
/// 标准库，没有时区数据库，无法完成 UTC 到本地时区的换算，因此这里接收已经由平台层或时间库
/// 转换好的本地时间分量，只负责按 `yyyy-MM-dd HH:mm` 格式化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalDateTime {
    /// 年份（按四位补零，例如 42 显示为 `0042`）。
    pub year: i32,
    /// 月份（1–12）。
    pub month: u32,
    /// 日（1–31）。
    pub day: u32,
    /// 小时（0–23）。
    pub hour: u32,
    /// 分钟（0–59）。
    pub minute: u32,
}

impl LocalDateTime {
    /// 创建一个本地日期时间分量。
    pub const fn new(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Self {
        Self {
            year,
            month,
            day,
            hour,
            minute,
        }
    }
}

/// 按二进制单位格式化字节数，例如 `12.4 MB`。负值显示为 `—`。
pub fn format_size(bytes: i64) -> String {
    if bytes < 0 {
        return DASH.to_owned();
    }

    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} {}", units[unit])
    } else {
        format!("{} {}", format_decimal_trimmed(value, 1), units[unit])
    }
}

/// 把时长格式化为 `hh:mm:ss`，较短的片段用 `mm:ss`。
///
/// 旧版接收 `TimeSpan`，负值显示为 `—`。Rust 的 [`Duration`] 不可为负；需要保留负值显示为
/// `—` 的边界时使用 [`format_duration_millis`]。不足一秒的部分会被截断（与旧版的
/// `Seconds` / `Minutes` 分量一致）。
pub fn format_duration(duration: Duration) -> String {
    let total_seconds = duration.as_secs();
    let hours = total_seconds / 3600;
    let minutes = (total_seconds / 60) % 60;
    let seconds = total_seconds % 60;

    if hours >= 1 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// 按毫秒格式化时长；负值（旧版负 `TimeSpan`）显示为 `—`，其余行为与 [`format_duration`]
/// 相同。
pub fn format_duration_millis(milliseconds: i64) -> String {
    if milliseconds < 0 {
        return DASH.to_owned();
    }

    format_duration(Duration::from_millis(milliseconds as u64))
}

/// 格式化以每秒比特数给出的码率。缺失或非正值显示为 `—`。
pub fn format_bitrate(bits_per_second: Option<i64>) -> String {
    let Some(bitrate) = bits_per_second else {
        return DASH.to_owned();
    };

    if bitrate <= 0 {
        return DASH.to_owned();
    }

    if bitrate >= 1_000_000 {
        format!(
            "{} Mbps",
            format_decimal_trimmed(bitrate as f64 / 1_000_000.0, 2)
        )
    } else {
        format!(
            "{} kbps",
            format_decimal_trimmed(bitrate as f64 / 1_000.0, 1)
        )
    }
}

/// 格式化帧率，最多保留两位小数。缺失或非正值显示为 `—`。
///
/// 与旧版一致，`NaN` 与正无穷不会被非正判断拦截，分别格式化为 `NaN fps` 与
/// `Infinity fps`。
pub fn format_frame_rate(frames_per_second: Option<f64>) -> String {
    let Some(frame_rate) = frames_per_second else {
        return DASH.to_owned();
    };

    if frame_rate <= 0.0 {
        return DASH.to_owned();
    }

    format!("{} fps", format_decimal_trimmed(frame_rate, 2))
}

/// 格式化分辨率；只要有一边未知或非正就返回破折号。
pub fn format_resolution(width: Option<i32>, height: Option<i32>) -> String {
    match (width, height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => format!("{width} × {height}"),
        _ => DASH.to_owned(),
    }
}

/// 格式化卡片和详情面板中使用的本地时间戳（`yyyy-MM-dd HH:mm`）。
///
/// 调用方需传入已经转换好的本地时间分量；时区换算由平台层负责（见 [`LocalDateTime`]）。
pub fn format_timestamp(value: LocalDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        value.year, value.month, value.day, value.hour, value.minute
    )
}

/// 把以毫秒给出的播放位置格式化为 `mm:ss`，时长达到一小时的媒体用 `h:mm:ss`。
/// 负值（未知位置）会显示为 `00:00`。
///
/// 旧版通过 `TimeSpan.FromMilliseconds` 计算，超出 `TimeSpan` 可表示范围的毫秒数会抛出
/// `ArgumentOutOfRangeException`；这里直接按 `i64` 全范围计算，不再抛异常。
pub fn format_time(milliseconds: i64) -> String {
    if milliseconds < 0 {
        return "00:00".to_owned();
    }

    let total_seconds = milliseconds as u64 / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds / 60) % 60;
    let seconds = total_seconds % 60;

    if hours >= 1 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// 模拟 .NET 自定义数字格式 `0.#` / `0.##`：
/// - 最多保留 `max_decimals` 位小数，去掉末尾多余的零和小数点；
/// - 舍入使用「中点远离零」（例如 1.25 保留一位小数得到 1.3），与 .NET 输出一致；
/// - `NaN` / `Infinity` / `-Infinity` 使用 .NET 的拼写。
fn format_decimal_trimmed(value: f64, max_decimals: usize) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }

    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity".to_owned()
        } else {
            "Infinity".to_owned()
        };
    }

    if value == 0.0 {
        return "0".to_owned();
    }

    let negative = value < 0.0;
    let magnitude = value.abs();
    let text = format!("{magnitude}");
    let (integer_part, fraction_part) = match text.split_once('.') {
        Some((integer, fraction)) => (integer, fraction),
        None => (text.as_str(), ""),
    };

    let mut result = if fraction_part.is_empty() {
        integer_part.to_owned()
    } else if fraction_part.len() <= max_decimals {
        let trimmed = fraction_part.trim_end_matches('0');
        combine_parts(integer_part, trimmed)
    } else {
        let (kept, rest) = fraction_part.split_at(max_decimals);
        let round_up = rest.as_bytes().first().is_some_and(|digit| *digit >= b'5');

        if round_up {
            round_up_decimal(integer_part, kept, max_decimals)
        } else {
            combine_parts(integer_part, kept.trim_end_matches('0'))
        }
    };

    if negative {
        result.insert(0, '-');
    }

    result
}

fn combine_parts(integer_part: &str, fraction_part: &str) -> String {
    if fraction_part.is_empty() {
        integer_part.to_owned()
    } else {
        format!("{integer_part}.{fraction_part}")
    }
}

fn round_up_decimal(integer_part: &str, kept_fraction: &str, max_decimals: usize) -> String {
    let mut digits = Vec::with_capacity(integer_part.len() + kept_fraction.len());
    digits.extend_from_slice(integer_part.as_bytes());
    digits.extend_from_slice(kept_fraction.as_bytes());

    let mut carry = true;

    for digit in digits.iter_mut().rev() {
        if !carry {
            break;
        }

        if *digit == b'9' {
            *digit = b'0';
        } else {
            *digit += 1;
            carry = false;
        }
    }

    if carry {
        digits.insert(0, b'1');
    }

    // 所有字节都来自 ASCII 数字，转换不会失败。
    let digits = std::str::from_utf8(&digits).expect("rounded digits are ASCII");
    let split = digits.len() - max_decimals;
    let (integer, fraction) = digits.split_at(split);

    combine_parts(integer, fraction.trim_end_matches('0'))
}

#[cfg(test)]
mod tests {
    use super::{
        LocalDateTime, format_bitrate, format_decimal_trimmed, format_duration,
        format_duration_millis, format_frame_rate, format_resolution, format_size, format_time,
        format_timestamp,
    };
    use std::time::Duration;

    #[test]
    fn size_is_formatted_in_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1), "1 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1024 * 1024), "1 MB");
        assert_eq!(format_size(1_310_720), "1.3 MB");
        assert_eq!(format_size(1_073_741_824), "1 GB");
        assert_eq!(format_size(1_099_511_627_776), "1 TB");
        assert_eq!(format_size(i64::MAX), "8388608 TB");
    }

    #[test]
    fn size_rounds_like_dotnet_and_rejects_negative_values() {
        assert_eq!(format_size(-1), "—");
        assert_eq!(format_size(i64::MIN), "—");
        // 1.0498 KB 向下舍入，1.0508 KB 向上舍入到一位小数。
        assert_eq!(format_size(1075), "1 KB");
        assert_eq!(format_size(1076), "1.1 KB");
        // 1.25 MB 的中点远离零舍入为 1.3 MB。
        assert_eq!(format_size(1_310_720), "1.3 MB");
    }

    #[test]
    fn duration_uses_hours_only_when_needed() {
        assert_eq!(format_duration(Duration::from_secs(0)), "00:00");
        assert_eq!(format_duration(Duration::from_millis(999)), "00:00");
        assert_eq!(format_duration(Duration::from_millis(59_999)), "00:59");
        assert_eq!(format_duration(Duration::from_secs(60)), "01:00");
        assert_eq!(format_duration(Duration::from_millis(3_599_999)), "59:59");
        assert_eq!(format_duration(Duration::from_secs(3600)), "01:00:00");
        assert_eq!(format_duration(Duration::from_secs(3600 * 10)), "10:00:00");
        assert_eq!(
            format_duration(Duration::from_secs(3600 * 100)),
            "100:00:00"
        );
    }

    #[test]
    fn signed_duration_millis_formats_negative_values_as_dash() {
        assert_eq!(format_duration_millis(-1), "—");
        assert_eq!(format_duration_millis(i64::MIN), "—");
        assert_eq!(format_duration_millis(0), "00:00");
        assert_eq!(format_duration_millis(3_600_000), "01:00:00");
        assert_eq!(format_duration_millis(86_399_999), "23:59:59");
    }

    #[test]
    fn bitrate_uses_mbps_or_kbps() {
        assert_eq!(format_bitrate(None), "—");
        assert_eq!(format_bitrate(Some(0)), "—");
        assert_eq!(format_bitrate(Some(-5)), "—");
        assert_eq!(format_bitrate(Some(1)), "0 kbps");
        assert_eq!(format_bitrate(Some(999)), "1 kbps");
        assert_eq!(format_bitrate(Some(1000)), "1 kbps");
        assert_eq!(format_bitrate(Some(1500)), "1.5 kbps");
        assert_eq!(format_bitrate(Some(999_999)), "1000 kbps");
        assert_eq!(format_bitrate(Some(1_000_000)), "1 Mbps");
        assert_eq!(format_bitrate(Some(1_411_200)), "1.41 Mbps");
        assert_eq!(format_bitrate(Some(1_500_000)), "1.5 Mbps");
        assert_eq!(format_bitrate(Some(2_500_000)), "2.5 Mbps");
        assert_eq!(format_bitrate(Some(i64::MAX)), "9223372036854.78 Mbps");
    }

    #[test]
    fn frame_rate_keeps_at_most_two_decimals() {
        assert_eq!(format_frame_rate(None), "—");
        assert_eq!(format_frame_rate(Some(0.0)), "—");
        assert_eq!(format_frame_rate(Some(-1.0)), "—");
        assert_eq!(format_frame_rate(Some(-0.0)), "—");
        assert_eq!(format_frame_rate(Some(f64::NEG_INFINITY)), "—");
        assert_eq!(format_frame_rate(Some(30.0)), "30 fps");
        assert_eq!(format_frame_rate(Some(23.976)), "23.98 fps");
        assert_eq!(format_frame_rate(Some(29.97)), "29.97 fps");
        assert_eq!(format_frame_rate(Some(59.94)), "59.94 fps");
        assert_eq!(format_frame_rate(Some(24.996)), "25 fps");
        assert_eq!(format_frame_rate(Some(0.004)), "0 fps");
    }

    #[test]
    fn frame_rate_follows_dotnet_for_non_finite_values() {
        assert_eq!(format_frame_rate(Some(f64::NAN)), "NaN fps");
        assert_eq!(format_frame_rate(Some(f64::INFINITY)), "Infinity fps");
    }

    #[test]
    fn resolution_requires_both_positive_dimensions() {
        assert_eq!(format_resolution(Some(1920), Some(1080)), "1920 × 1080");
        assert_eq!(format_resolution(None, Some(1080)), "—");
        assert_eq!(format_resolution(Some(1920), None), "—");
        assert_eq!(format_resolution(None, None), "—");
        assert_eq!(format_resolution(Some(0), Some(1080)), "—");
        assert_eq!(format_resolution(Some(1920), Some(0)), "—");
        assert_eq!(format_resolution(Some(-1), Some(1080)), "—");
        assert_eq!(format_resolution(Some(1920), Some(-1)), "—");
    }

    #[test]
    fn timestamp_is_formatted_with_zero_padding() {
        assert_eq!(
            format_timestamp(LocalDateTime::new(2024, 3, 5, 9, 7)),
            "2024-03-05 09:07"
        );
        assert_eq!(
            format_timestamp(LocalDateTime::new(42, 1, 2, 3, 4)),
            "0042-01-02 03:04"
        );
        assert_eq!(
            format_timestamp(LocalDateTime::new(2000, 12, 31, 23, 59)),
            "2000-12-31 23:59"
        );
        assert_eq!(
            format_timestamp(LocalDateTime::new(1999, 1, 1, 0, 0)),
            "1999-01-01 00:00"
        );
    }

    #[test]
    fn time_uses_mm_ss_or_h_mm_ss() {
        assert_eq!(format_time(-1), "00:00");
        assert_eq!(format_time(i64::MIN), "00:00");
        assert_eq!(format_time(0), "00:00");
        assert_eq!(format_time(999), "00:00");
        assert_eq!(format_time(1000), "00:01");
        assert_eq!(format_time(59_999), "00:59");
        assert_eq!(format_time(60_000), "01:00");
        assert_eq!(format_time(3_599_999), "59:59");
        assert_eq!(format_time(3_600_000), "1:00:00");
        assert_eq!(format_time(3_600_001), "1:00:00");
        assert_eq!(format_time(36_000_000), "10:00:00");
        assert_eq!(format_time(360_000_000), "100:00:00");
        assert_eq!(format_time(i64::MAX), "2562047788015:12:55");
    }

    #[test]
    fn decimal_formatting_rounds_half_away_from_zero() {
        assert_eq!(format_decimal_trimmed(1.25, 1), "1.3");
        assert_eq!(format_decimal_trimmed(1.35, 1), "1.4");
        assert_eq!(format_decimal_trimmed(1.45, 1), "1.5");
        assert_eq!(format_decimal_trimmed(2.25, 1), "2.3");
        assert_eq!(format_decimal_trimmed(1.05, 1), "1.1");
        assert_eq!(format_decimal_trimmed(1.005, 2), "1.01");
        assert_eq!(format_decimal_trimmed(999.95, 1), "1000");
        assert_eq!(format_decimal_trimmed(999.99, 1), "1000");
        assert_eq!(format_decimal_trimmed(1.0, 2), "1");
        assert_eq!(format_decimal_trimmed(0.0, 2), "0");
    }

    #[test]
    fn decimal_formatting_handles_non_finite_values() {
        assert_eq!(format_decimal_trimmed(f64::NAN, 2), "NaN");
        assert_eq!(format_decimal_trimmed(f64::INFINITY, 2), "Infinity");
        assert_eq!(format_decimal_trimmed(f64::NEG_INFINITY, 2), "-Infinity");
    }
}
