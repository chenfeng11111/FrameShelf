//! 名称自然排序规则。
//!
//! 旧版通过 Windows 的 `StrCmpLogicalW` 比较文件夹名：连续数字按数值比较，因此「2月」
//! 排在「10月」之前；比较不区分大小写，仅在大小写上不同的名称再用序数比较保证顺序稳定。
//!
//! 核心规则 crate 不能依赖 Windows API，因此这里定义 [`NameComparer`] 抽象，并提供一个
//! 纯 Rust 的近似实现 [`PortableNaturalComparer`]。**它与 `StrCmpLogicalW` 行为接近但不完全
//! 相同**（例如不同区域设置下的排序权重、特殊字符与标点的处理可能不同）；Windows 平台正式
//! 实现仍由 `frameshelf-platform-win` 提供，并实现 [`NameComparer`] 注入到所有名称比较规则。

use std::cmp::Ordering;

/// 名称比较器。文件夹树等规则只依赖此 trait，不写死具体比较实现。
pub trait NameComparer: Send + Sync {
    /// 比较两个名称，返回它们的相对顺序。
    fn compare(&self, a: &str, b: &str) -> Ordering;
}

impl<T: NameComparer + ?Sized> NameComparer for &T {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        (**self).compare(a, b)
    }
}

/// 纯 Rust 的自然排序比较器。
///
/// 行为：
/// - 连续的 ASCII 数字按数值比较（忽略前导零），因此 `"2月" < "10月"`、`"第2章" < "第10章"`；
/// - 其他字符不区分大小写比较（使用 Unicode 小写映射）；
/// - 主比较相等时（例如仅大小写不同，或数字前导零不同但数值相同）再用原字符串的序数比较兜底，
///   与旧版「系统比较忽略大小写时再用序数比较」的意图一致。
///
/// 与 `StrCmpLogicalW` 行为接近但不完全相同；Windows 平台正式实现仍由
/// `frameshelf-platform-win` 提供。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PortableNaturalComparer;

impl PortableNaturalComparer {
    /// 创建一个比较器；它不保存任何状态。
    pub const fn new() -> Self {
        Self
    }
}

impl NameComparer for PortableNaturalComparer {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        match compare_ignoring_case_and_number_width(a, b) {
            Ordering::Equal => a.cmp(b),
            ordering => ordering,
        }
    }
}

/// 忽略大小写与数字前导零的主比较；完全相等时返回 [`Ordering::Equal`]。
fn compare_ignoring_case_and_number_width(a: &str, b: &str) -> Ordering {
    let left = a.to_lowercase();
    let right = b.to_lowercase();
    let left_bytes = left.as_bytes();
    let right_bytes = right.as_bytes();
    let mut left_index = 0;
    let mut right_index = 0;

    while left_index < left_bytes.len() && right_index < right_bytes.len() {
        let left_char = next_char(&left, left_index);
        let right_char = next_char(&right, right_index);

        if left_char.is_ascii_digit() && right_char.is_ascii_digit() {
            let left_start = left_index;
            while left_index < left_bytes.len() && left_bytes[left_index].is_ascii_digit() {
                left_index += 1;
            }

            let right_start = right_index;
            while right_index < right_bytes.len() && right_bytes[right_index].is_ascii_digit() {
                right_index += 1;
            }

            let left_digits = trim_leading_zeros(&left_bytes[left_start..left_index]);
            let right_digits = trim_leading_zeros(&right_bytes[right_start..right_index]);
            let ordering = left_digits
                .len()
                .cmp(&right_digits.len())
                .then_with(|| left_digits.cmp(right_digits));

            if ordering != Ordering::Equal {
                return ordering;
            }
        } else {
            let ordering = left_char.cmp(&right_char);

            if ordering != Ordering::Equal {
                return ordering;
            }

            left_index += left_char.len_utf8();
            right_index += right_char.len_utf8();
        }
    }

    // 两边都已按完整字符推进，剩余字节数只需判断哪边还有内容。
    (left_bytes.len() - left_index).cmp(&(right_bytes.len() - right_index))
}

fn next_char(text: &str, index: usize) -> char {
    text[index..]
        .chars()
        .next()
        .expect("index always points at a character boundary inside text")
}

fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let mut start = 0;

    while start + 1 < digits.len() && digits[start] == b'0' {
        start += 1;
    }

    &digits[start..]
}

#[cfg(test)]
mod tests {
    use super::{NameComparer, PortableNaturalComparer};
    use std::cmp::Ordering;

    fn compare(a: &str, b: &str) -> Ordering {
        PortableNaturalComparer::new().compare(a, b)
    }

    #[test]
    fn consecutive_numbers_are_compared_by_value() {
        assert_eq!(compare("2月", "10月"), Ordering::Less);
        assert_eq!(compare("第1章", "第2章"), Ordering::Less);
        assert_eq!(compare("第2章", "第10章"), Ordering::Less);
        assert_eq!(compare("9", "10"), Ordering::Less);
        assert_eq!(compare("file2", "file10"), Ordering::Less);
        assert_eq!(compare("file2a", "file2b"), Ordering::Less);
        assert_eq!(compare("file10", "file2"), Ordering::Greater);
    }

    #[test]
    fn numbers_are_compared_without_parsing_overflow() {
        assert_eq!(
            compare(
                "a99999999999999999999999999999999999",
                "a100000000000000000000000000000000000",
            ),
            Ordering::Less
        );
        assert_eq!(
            compare("a18446744073709551616", "a18446744073709551615",),
            Ordering::Greater
        );
    }

    #[test]
    fn leading_zeros_do_not_change_the_numeric_value() {
        // 主比较数值相等，随后用序数比较兜底："a01" < "a1"。
        assert_eq!(compare("a01", "a1"), Ordering::Less);
        assert_eq!(compare("a001", "a01"), Ordering::Less);
        assert_eq!(compare("a0", "a00"), Ordering::Less);
        // 数值不相等时前导零不影响结果。
        assert_eq!(compare("a0010", "a2"), Ordering::Greater);
        assert_eq!(compare("a2", "a0010"), Ordering::Less);
    }

    #[test]
    fn comparison_is_case_insensitive_with_ordinal_tiebreak() {
        assert_eq!(compare("alpha", "Beta"), Ordering::Less);
        assert_eq!(compare("ALPHA", "alpha"), Ordering::Less);
        // 仅大小写不同时按序数比较，因此大写在前。
        assert_eq!(compare("Travel", "travel"), Ordering::Less);
        assert_eq!(compare("travel", "Travel"), Ordering::Greater);
        // 大小写不影响数字比较。
        assert_eq!(compare("A2", "a10"), Ordering::Less);
    }

    #[test]
    fn shorter_names_sort_before_longer_prefixes() {
        assert!(compare("a", "a1") == Ordering::Less);
        assert!(compare("a1", "a1b") == Ordering::Less);
        assert!(compare("", "a") == Ordering::Less);
        assert!(compare("a", "") == Ordering::Greater);
        assert!(compare("", "") == Ordering::Equal);
    }

    #[test]
    fn non_ascii_digits_are_compared_as_characters() {
        // 只有 ASCII 数字按数值比较；其他 Unicode 数字按字符序。
        assert_eq!(compare("a١", "a٢"), Ordering::Less);
    }

    #[test]
    fn comparer_sorts_a_list_naturally() {
        let mut names = vec![
            "第10章", "2月", "10月", "1月", "第2章", "第1章", "Alpha", "beta",
        ];
        names.sort_by(|left, right| compare(left, right));

        assert_eq!(
            names,
            vec![
                "1月", "2月", "10月", "Alpha", "beta", "第1章", "第2章", "第10章",
            ]
        );
    }

    #[test]
    fn comparer_is_antisymmetric_and_reflexive() {
        let names = [
            "a", "A", "a01", "a1", "a1b", "a2", "10", "2", "第10章", "第2章", "",
        ];

        for left in names {
            assert_eq!(compare(left, left), Ordering::Equal);

            for right in names {
                assert_eq!(compare(left, right), compare(right, left).reverse());
            }
        }
    }

    #[test]
    fn trait_object_and_reference_can_be_used() {
        let comparer = PortableNaturalComparer;
        let dynamic: &dyn NameComparer = &comparer;
        assert_eq!(dynamic.compare("2", "10"), Ordering::Less);
        let reference = &&comparer;
        let reference: &dyn NameComparer = reference;
        assert_eq!(reference.compare("2", "10"), Ordering::Less);
    }
}
