//! 视频预览的播放速度规则（对应旧版 `Models/PlaybackRates.cs`）。
//!
//! 为视频提供的播放速度，以正常速度的倍数表示。LibVLC 接受大约 0.25× 到 4× 之间的任意速率；
//! 预览只提供用户实际会选用的那几档速度。

/// 正常速度；未选择其他速度时使用。
pub const NORMAL: f64 = 1.0;

/// 预览速度选择器提供的速度，最慢的排在最前。
pub const SUPPORTED: [f64; 6] = [0.5, 0.75, NORMAL, 1.25, 1.5, 2.0];

/// 把已保存或计算出的速度映射为最接近的可用速度。缺失或无效的值（零、负数、NaN 或无穷大）
/// 会被换成 [`NORMAL`]，而不是一个播放器会拒绝的速度。
///
/// 两个可用速度与输入等距时保留列表中靠前的那个，与旧版使用严格小于比较、遍历有序列表一致。
pub fn normalize(rate: f64) -> f64 {
    if rate.is_nan() || rate.is_infinite() || rate <= 0.0 {
        return NORMAL;
    }

    let mut closest = NORMAL;
    let mut distance = f64::MAX;

    for supported in SUPPORTED {
        let difference = (supported - rate).abs();

        if difference < distance {
            distance = difference;
            closest = supported;
        }
    }

    closest
}

/// 速度的显示文本，例如 `1.25×`。始终使用点作为小数分隔符。
///
/// 复刻 .NET `rate.ToString("0.##", CultureInfo.InvariantCulture)`：最多两位小数，
/// 去掉末尾多余的零与小数点，舍入采用「中点远离零」。
pub fn format(rate: f64) -> String {
    format!("{}×", format_decimal_trimmed(rate, 2))
}

/// 模拟 .NET 自定义数字格式 `0.##`（最多保留两位小数，去掉末尾的零）。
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

    let mut result = if fraction_part.len() <= max_decimals {
        combine_parts(integer_part, fraction_part.trim_end_matches('0'))
    } else {
        let (kept, rest) = fraction_part.split_at(max_decimals);
        let round_up = rest.as_bytes().first().is_some_and(|digit| *digit >= b'5');

        if round_up {
            round_up_decimal(integer_part, kept)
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

fn round_up_decimal(integer_part: &str, kept: &str) -> String {
    let kept_number: u32 = kept.parse().unwrap_or(0);

    if kept_number + 1 == 100 {
        return increment_digits(integer_part);
    }

    let fraction = format!("{:02}", kept_number + 1);
    combine_parts(integer_part, fraction.trim_end_matches('0'))
}

fn increment_digits(digits: &str) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    let mut index = bytes.len();

    loop {
        if index == 0 {
            bytes.insert(0, b'1');
            break;
        }

        index -= 1;

        if bytes[index] == b'9' {
            bytes[index] = b'0';
        } else {
            bytes[index] += 1;
            break;
        }
    }

    String::from_utf8(bytes).unwrap_or_else(|_| digits.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{NORMAL, SUPPORTED, format, normalize};
    use crate::models::AppSettings;

    #[test]
    fn the_offered_speeds_run_from_half_to_double_speed() {
        assert_eq!(SUPPORTED, [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]);
        assert_eq!(NORMAL, 1.0);
        assert!(SUPPORTED.contains(&NORMAL));
    }

    #[test]
    fn stored_speeds_snap_to_the_nearest_offered_one() {
        let cases = [
            (0.5, 0.5),
            (0.75, 0.75),
            (1.0, 1.0),
            (1.25, 1.25),
            (1.9, 2.0),
            (1.7, 1.5),
            (1.1, 1.0),
            (0.4, 0.5),
            (9.0, 2.0),
            (0.0, 1.0),
            (-1.5, 1.0),
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
        ];

        for (rate, expected) in cases {
            assert_eq!(normalize(rate), expected, "{rate}");
        }
    }

    #[test]
    fn labels_use_a_dot_and_the_multiplication_sign() {
        let cases = [
            (0.5, "0.5×"),
            (0.75, "0.75×"),
            (1.0, "1×"),
            (1.25, "1.25×"),
            (1.5, "1.5×"),
            (2.0, "2×"),
        ];

        for (rate, expected) in cases {
            assert_eq!(format(rate), expected, "{rate}");
        }
    }

    #[test]
    fn default_constant_matches_app_settings_default() {
        assert_eq!(AppSettings::default().playback_rate, NORMAL);
    }

    #[test]
    fn invalid_and_tied_speeds_are_handled_predictably() {
        assert_eq!(normalize(f64::NEG_INFINITY), 1.0);
        assert_eq!(normalize(-0.0), 1.0);
        // 等距时保留列表里靠前的速度。
        assert_eq!(normalize(0.625), 0.5);
        assert_eq!(normalize(0.875), 0.75);
        assert_eq!(normalize(1.375), 1.25);
        assert_eq!(normalize(1.75), 1.5);
    }

    #[test]
    fn format_rounds_and_trims_like_net_invariant_format() {
        assert_eq!(format(0.0), "0×");
        assert_eq!(format(-0.0), "0×");
        assert_eq!(format(0.1), "0.1×");
        assert_eq!(format(2.50), "2.5×");
        // 四舍五入到两位小数，中点远离零。
        assert_eq!(format(1.005), "1.01×");
        assert_eq!(format(-1.005), "-1.01×");
        assert_eq!(format(1.199), "1.2×");
        assert_eq!(format(1.999), "2×");
        assert_eq!(format(9.999), "10×");
    }
}
