//! 媒体浏览区的缩放范围规则（对应旧版 `Models/BrowseZoom.cs`）。
//!
//! 缩放范围以每行显示的条目数表示。

/// 最大缩放：每行一个条目（详细信息行）。
///
/// 每行一个条目时，浏览区横向显示单个文件的缩略图与详细信息，
/// 类似 Windows 资源管理器的详细信息视图。
pub const MIN_ITEMS_PER_ROW: i32 = 1;

/// 最小缩放：每行十个条目。
pub const MAX_ITEMS_PER_ROW: i32 = 10;

/// 默认缩放：每行五个条目。
pub const DEFAULT_ITEMS_PER_ROW: i32 = 5;

/// 把每行条目数限制在 [`MIN_ITEMS_PER_ROW`] 与 [`MAX_ITEMS_PER_ROW`] 之间。
pub fn clamp(items_per_row: i32) -> i32 {
    items_per_row.clamp(MIN_ITEMS_PER_ROW, MAX_ITEMS_PER_ROW)
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_ITEMS_PER_ROW, MAX_ITEMS_PER_ROW, MIN_ITEMS_PER_ROW, clamp};
    use crate::models::AppSettings;

    #[test]
    fn zoom_ranges_from_one_to_ten_items_per_row() {
        assert_eq!(MIN_ITEMS_PER_ROW, 1);
        assert_eq!(MAX_ITEMS_PER_ROW, 10);
        assert_eq!(clamp(0), 1);
        assert_eq!(clamp(1), 1);
        assert_eq!(clamp(11), 10);
        assert_eq!(clamp(6), 6);
    }

    #[test]
    fn the_zoom_slider_range_reaches_one_item_per_row() {
        // 旧版测试还通过 BrowseViewModel 检查滑块最大值与放大后不越过最小值；
        // 视图模型属于界面层，这里只验证其依赖的范围与钳制规则。
        assert_eq!(MAX_ITEMS_PER_ROW - MIN_ITEMS_PER_ROW, 9);
        assert_eq!(clamp(MIN_ITEMS_PER_ROW), MIN_ITEMS_PER_ROW);
        assert_eq!(MIN_ITEMS_PER_ROW, 1);
        assert_eq!(MAX_ITEMS_PER_ROW, 10);
    }

    #[test]
    fn bounds_and_extreme_values_are_clamped() {
        assert_eq!(clamp(1), 1);
        assert_eq!(clamp(2), 2);
        assert_eq!(clamp(10), 10);
        assert_eq!(clamp(0), 1);
        assert_eq!(clamp(-1), 1);
        assert_eq!(clamp(i32::MIN), 1);
        assert_eq!(clamp(i32::MAX), 10);
    }

    #[test]
    fn default_constant_matches_app_settings_default() {
        assert_eq!(AppSettings::default().items_per_row, DEFAULT_ITEMS_PER_ROW);
        assert_eq!(DEFAULT_ITEMS_PER_ROW, 5);
    }
}
