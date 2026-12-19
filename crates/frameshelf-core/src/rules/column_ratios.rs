//! 主窗口三栏比例规则（对应旧版 `Models/ColumnRatios.cs`）。
//!
//! 主窗口的水平分割按三栏共同分配到的宽度比例保存（不含分隔条本身）。用比例而非像素，
//! 可在窗口被缩放、最大化或以其他尺寸重新打开时，保持用户拖动出的布局。

/// 左栏的默认比例：在默认窗口尺寸 1320 px 下，三栏共分配 1296 px，其中左栏为 260 px。
pub const DEFAULT_LEFT: f64 = 260.0 / 1296.0;

/// 右栏的默认比例：同样是 1296 px 中的 380 px。
pub const DEFAULT_RIGHT: f64 = 380.0 / 1296.0;

/// 侧栏可保留的最小比例。
pub const MIN_SIDE: f64 = 0.02;

/// 侧栏可占用的最大比例。
pub const MAX_SIDE: f64 = 0.85;

/// 中间栏至少保留的比例，使其不会被压没。
pub const MIN_MIDDLE: f64 = 0.10;

/// 把两个侧栏比例限制到可用的布局：无效值回退到默认值，每个侧栏都保持在
/// [`MIN_SIDE`] / [`MAX_SIDE`] 之内；若两者会把中间栏压到小于
/// [`MIN_MIDDLE`]，则同时按比例缩小。
pub fn normalize(left: f64, right: f64) -> (f64, f64) {
    let mut left = normalize_side(left, DEFAULT_LEFT);
    let mut right = normalize_side(right, DEFAULT_RIGHT);

    let maximum = 1.0 - MIN_MIDDLE;

    if left + right > maximum {
        let scale = maximum / (left + right);
        left *= scale;
        right *= scale;
    }

    (left, right)
}

/// 缺失、不是数字或不为正数的比例视为“未保存”，回退到默认值：损坏的文件不能把某一栏压到最小值。
/// 仅为极端值的正数比例则会被限制到范围内，因为那是用户亲手拖出来的。
fn normalize_side(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value.clamp(MIN_SIDE, MAX_SIDE)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_LEFT, DEFAULT_RIGHT, MAX_SIDE, MIN_MIDDLE, MIN_SIDE, normalize};
    use crate::models::AppSettings;

    fn assert_close(actual: f64, expected: f64, epsilon: f64) {
        assert!(
            (actual - expected).abs() <= epsilon,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn the_default_layout_keeps_the_default_pixel_widths() {
        // 1320 px 的窗口减去边框和两个 5 px 分隔条，就是各列共享的宽度；
        // 默认窗口中三列依次为 260 / 656 / 380。
        let shared = 1296.0;
        let (left, right) = normalize(DEFAULT_LEFT, DEFAULT_RIGHT);

        assert_close(left * shared, 260.0, 1e-3);
        assert_close((1.0 - left - right) * shared, 656.0, 1e-3);
        assert_close(right * shared, 380.0, 1e-3);
    }

    #[test]
    fn usable_shares_are_kept() {
        let (left, right) = normalize(0.25, 0.3);

        assert_eq!(left, 0.25);
        assert_eq!(right, 0.3);
    }

    #[test]
    fn unusable_shares_fall_back_to_the_defaults() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -0.5] {
            let (left, right) = normalize(value, value);

            assert_eq!(left, DEFAULT_LEFT, "{value}");
            assert_eq!(right, DEFAULT_RIGHT, "{value}");
        }
    }

    #[test]
    fn a_side_column_is_not_allowed_to_collapse_or_swallow_the_window() {
        let (left, right) = normalize(0.001, 2.0);

        assert_eq!(left, MIN_SIDE);
        assert_eq!(right, MAX_SIDE);
    }

    #[test]
    fn shares_that_leave_no_middle_column_are_scaled_down_together() {
        let (left, right) = normalize(0.6, 0.6);

        assert_close(left + right, 1.0 - MIN_MIDDLE, 1e-6);
        assert_close(left, right, 1e-6);
    }

    #[test]
    fn only_a_single_oversized_side_is_scaled_down() {
        let (left, right) = normalize(0.85, 0.5);

        assert_close(left + right, 1.0 - MIN_MIDDLE, 1e-6);
        assert!(left > right);
    }

    #[test]
    fn the_middle_column_always_keeps_its_minimum() {
        for (left, right) in [
            (0.9, 0.9),
            (0.02, 0.02),
            (0.5, 0.5),
            (0.8, 0.8),
            (MAX_SIDE, MAX_SIDE),
        ] {
            let (normalized_left, normalized_right) = normalize(left, right);

            assert!(normalized_left > 0.0);
            assert!(normalized_right > 0.0);
            assert!(
                1.0 - normalized_left - normalized_right >= MIN_MIDDLE - 1e-9,
                "{left}, {right}"
            );
        }
    }

    #[test]
    fn default_constants_match_app_settings_defaults() {
        let settings = AppSettings::default();

        assert_eq!(settings.left_column_ratio, DEFAULT_LEFT);
        assert_eq!(settings.right_column_ratio, DEFAULT_RIGHT);
    }
}
