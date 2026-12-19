//! 自然排序（`StrCmpLogicalW`）。
//!
//! 旧版 [`NaturalStringComparer`] 直接调用 `shlwapi!StrCmpLogicalW` 比较文件夹名、标签分组名等内容：
//! 连续数字按数值比较（「2月」排在「10月」之前），比较不区分大小写。系统比较在仅大小写不同时
//! 返回 0，此时旧版再用 `string.CompareOrdinal`（按 UTF-16 码元的序数比较）兜底，使顺序保持稳定。
//!
//! 该 API 是纯函数，不依赖 COM 或线程单元，可以从任意线程并发调用。
//!
//! [`NaturalStringComparer`]: legacy/wpf/src/FrameShelf.App/Helpers/NaturalStringComparer.cs

use std::cmp::Ordering;

use frameshelf_core::rules::natural_sort::NameComparer;
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::PCWSTR;

/// 与 Windows 资源管理器一致的自然排序比较器。
///
/// 无状态、`Send + Sync`，可以按值复制后注入到核心层的名称比较规则中。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowsNameComparer;

impl WindowsNameComparer {
    /// 创建一个比较器；它不保存任何状态。
    pub const fn new() -> Self {
        Self
    }
}

impl NameComparer for WindowsNameComparer {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }

        let left = to_wide_null(a);
        let right = to_wide_null(b);
        // SAFETY: 两个缓冲区都由 `to_wide_null` 生成，包含结尾 NUL 且在调用期间保持存活；
        // `StrCmpLogicalW` 只读取以 NUL 结尾的 UTF-16 字符串，不保留指针。
        let result = unsafe { StrCmpLogicalW(PCWSTR(left.as_ptr()), PCWSTR(right.as_ptr())) };

        if result == 0 {
            // 系统比较忽略大小写（例如 "Travel" 与 "travel" 返回 0），再按 UTF-16 码元序数比较，
            // 与旧版 `string.CompareOrdinal` 的分母一致，保证仅大小写不同的名称顺序稳定。
            a.encode_utf16().cmp(b.encode_utf16())
        } else if result < 0 {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    }
}

/// 把字符串编码为以 NUL 结尾的 UTF-16 缓冲区。
fn to_wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::WindowsNameComparer;
    use frameshelf_core::rules::natural_sort::NameComparer;
    use std::cmp::Ordering;

    fn compare(a: &str, b: &str) -> Ordering {
        WindowsNameComparer::new().compare(a, b)
    }

    #[test]
    fn consecutive_numbers_are_compared_by_value() {
        assert_eq!(compare("2月", "10月"), Ordering::Less);
        assert_eq!(compare("10月", "2月"), Ordering::Greater);
        assert_eq!(compare("file2", "file10"), Ordering::Less);
        assert_eq!(compare("第2章", "第10章"), Ordering::Less);
        assert_eq!(compare("9", "10"), Ordering::Less);
    }

    #[test]
    fn comparison_is_case_insensitive() {
        assert_eq!(compare("alpha", "Beta"), Ordering::Less);
        assert_eq!(compare("Beta", "alpha"), Ordering::Greater);
        // 数字与大小写混合时数字仍按数值比较。
        assert_eq!(compare("A2", "a10"), Ordering::Less);
        assert_eq!(compare("a2", "A10"), Ordering::Less);
    }

    #[test]
    fn case_only_differences_use_ordinal_tiebreak() {
        // 旧版：StrCmpLogicalW 返回 0 时用序数比较，大写字母码元更小，因此大写在前。
        assert_eq!(compare("Travel", "travel"), Ordering::Less);
        assert_eq!(compare("travel", "Travel"), Ordering::Greater);
        assert_eq!(compare("ALPHA", "alpha"), Ordering::Less);
        assert_eq!(compare("alpha", "ALPHA"), Ordering::Greater);
        assert_eq!(compare("Alpha", "alpha"), Ordering::Less);
        assert_eq!(compare("Alpha", "ALPHA"), Ordering::Greater);
    }

    #[test]
    fn sorting_a_list_matches_legacy_expectations() {
        let mut months = vec!["10月", "2月", "1月"];
        months.sort_by(|left, right| compare(left, right));
        assert_eq!(months, vec!["1月", "2月", "10月"]);

        let mut chapters = vec!["第10章", "第2章", "第1章"];
        chapters.sort_by(|left, right| compare(left, right));
        assert_eq!(chapters, vec!["第1章", "第2章", "第10章"]);

        let mut case_names = vec!["beta", "Alpha", "alpha", "ALPHA", "Beta"];
        case_names.sort_by(|left, right| compare(left, right));
        assert_eq!(case_names, vec!["ALPHA", "Alpha", "alpha", "Beta", "beta"]);

        let mut media = vec!["clip12.mp4", "clip2.mp4", "Clip10.mp4", "clip1.mp4"];
        media.sort_by(|left, right| compare(left, right));
        assert_eq!(
            media,
            vec!["clip1.mp4", "clip2.mp4", "Clip10.mp4", "clip12.mp4"]
        );
    }

    #[test]
    fn identical_strings_are_equal_and_order_is_antisymmetric() {
        assert_eq!(compare("", ""), Ordering::Equal);
        assert_eq!(compare("旅行", "旅行"), Ordering::Equal);

        let names = [
            "a", "A", "a01", "a1", "a2", "10", "2", "第10章", "第2章", "",
        ];
        for left in names {
            for right in names {
                assert_eq!(compare(left, right), compare(right, left).reverse());
            }
        }
    }
}
