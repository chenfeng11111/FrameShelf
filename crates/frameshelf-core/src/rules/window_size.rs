//! 决定可调整大小的窗口重新打开时使用哪个尺寸。
//!
//! 尺寸来自设置文件，因此可能已经过时或来自别的环境：在大显示器上保存的宽度不能把窗口挤出
//! 更小的屏幕，小于窗口最小值的数值也不能让它无法使用。这些规则是纯函数，因此无需窗口即可测试。

/// 窗口未声明最小值时使用的最小宽度。
pub const FALLBACK_MIN_WIDTH: f64 = 200.0;

/// 窗口未声明最小值时使用的最小高度。
pub const FALLBACK_MIN_HEIGHT: f64 = 150.0;

/// 把保存的尺寸裁剪到窗口允许的范围内。
///
/// 当保存的尺寸完全不可用时（缺失、为零、为负或不是数字）返回 `None`，此时窗口保留它自己声明
/// 的尺寸；旧版通过返回 `false` 并把两个输出参数置为 `0` 表达这一情况。成功时返回
/// `Some((clamped_width, clamped_height))`。
///
/// 参数含义：
/// - `width` / `height`：保存的宽度与高度；
/// - `min_width` / `min_height`：窗口的 `MinWidth` / `MinHeight`；窗口未声明时为非正值；
/// - `max_width` / `max_height`：允许的最大宽度与高度（工作区）；不受限时为无穷大（缺失、
///   非有限值或非正值也视为不受限）。
pub fn try_clamp(
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
    max_width: f64,
    max_height: f64,
) -> Option<(f64, f64)> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }

    let minimum_width = normalize_minimum(min_width, FALLBACK_MIN_WIDTH);
    let minimum_height = normalize_minimum(min_height, FALLBACK_MIN_HEIGHT);

    // 比最小值更小的工作区不能压过最小值：窗口会保留其最小值，使内容仍然可达，
    // 用户也仍然能调整它的大小。
    let maximum_width = if max_width.is_finite() && max_width > 0.0 {
        max_width.max(minimum_width)
    } else {
        f64::INFINITY
    };
    let maximum_height = if max_height.is_finite() && max_height > 0.0 {
        max_height.max(minimum_height)
    } else {
        f64::INFINITY
    };

    let clamped_width = width.clamp(minimum_width, maximum_width);
    let clamped_height = height.clamp(minimum_height, maximum_height);

    Some((clamped_width, clamped_height))
}

fn normalize_minimum(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::{FALLBACK_MIN_HEIGHT, FALLBACK_MIN_WIDTH, try_clamp};

    #[test]
    fn unusable_sizes_are_rejected() {
        let cases = [
            (0.0, 900.0),
            (1360.0, 0.0),
            (-1360.0, 900.0),
            (f64::NAN, 900.0),
            (1360.0, f64::INFINITY),
            (f64::NEG_INFINITY, 900.0),
        ];

        for (width, height) in cases {
            assert!(
                try_clamp(width, height, 1000.0, 640.0, 1920.0, 1040.0).is_none(),
                "{width} x {height}"
            );
        }
    }

    #[test]
    fn a_stored_size_that_fits_is_kept() {
        let clamped = try_clamp(1360.0, 900.0, 1000.0, 640.0, 1920.0, 1040.0);

        assert_eq!(clamped, Some((1360.0, 900.0)));
    }

    #[test]
    fn a_stored_size_larger_than_the_screen_is_shrunk_to_it() {
        let clamped = try_clamp(2600.0, 1600.0, 1000.0, 640.0, 1920.0, 1040.0);

        assert_eq!(clamped, Some((1920.0, 1040.0)));
    }

    #[test]
    fn a_stored_size_smaller_than_the_minimum_is_grown_to_it() {
        let clamped = try_clamp(320.0, 240.0, 1000.0, 640.0, 1920.0, 1040.0);

        assert_eq!(clamped, Some((1000.0, 640.0)));
    }

    #[test]
    fn the_minimum_wins_over_a_screen_that_is_smaller_than_it() {
        let clamped = try_clamp(1500.0, 900.0, 1000.0, 640.0, 800.0, 500.0);

        assert_eq!(clamped, Some((1000.0, 640.0)));
    }

    #[test]
    fn a_window_without_minimum_falls_back_to_the_defaults() {
        let clamped = try_clamp(120.0, 100.0, f64::NAN, 0.0, f64::INFINITY, f64::INFINITY);

        assert_eq!(clamped, Some((FALLBACK_MIN_WIDTH, FALLBACK_MIN_HEIGHT)));
        assert_eq!(FALLBACK_MIN_WIDTH, 200.0);
        assert_eq!(FALLBACK_MIN_HEIGHT, 150.0);
    }

    #[test]
    fn missing_maximums_do_not_bound_the_size() {
        let clamped = try_clamp(1920.0, 1080.0, 1000.0, 640.0, f64::NAN, 0.0);

        assert_eq!(clamped, Some((1920.0, 1080.0)));
    }

    #[test]
    fn negative_zero_and_non_finite_minimums_fall_back() {
        let clamped = try_clamp(100.0, 100.0, -0.0, f64::NEG_INFINITY, f64::NAN, -50.0);

        assert_eq!(clamped, Some((FALLBACK_MIN_WIDTH, FALLBACK_MIN_HEIGHT)));
    }

    #[test]
    fn negative_zero_and_non_finite_values_are_rejected() {
        assert!(try_clamp(-0.0, 900.0, 1000.0, 640.0, 1920.0, 1040.0).is_none());
        assert!(try_clamp(1360.0, -0.0, 1000.0, 640.0, 1920.0, 1040.0).is_none());
        assert!(try_clamp(f64::NAN, f64::NAN, 1000.0, 640.0, 1920.0, 1040.0).is_none());
        assert!(try_clamp(f64::INFINITY, 900.0, 1000.0, 640.0, 1920.0, 1040.0).is_none());
    }

    #[test]
    fn exact_boundaries_are_kept() {
        let clamped = try_clamp(1000.0, 1040.0, 1000.0, 640.0, 1920.0, 1040.0);

        assert_eq!(clamped, Some((1000.0, 1040.0)));
    }

    #[test]
    fn maximums_smaller_than_the_minimum_are_clamped_up_to_the_minimum() {
        let clamped = try_clamp(1500.0, 900.0, 1000.0, 640.0, 999.0, 639.0);

        assert_eq!(clamped, Some((1000.0, 640.0)));
    }

    #[test]
    fn zero_and_negative_maximums_are_unbounded() {
        let clamped = try_clamp(5000.0, 4000.0, 1000.0, 640.0, 0.0, -10.0);

        assert_eq!(clamped, Some((5000.0, 4000.0)));
    }
}
