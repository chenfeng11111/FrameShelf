//! 评分备注规则（对应旧版 `Models/RatingNoteRules.cs`）。
//!
//! 评分备注的规则。该备注是显示在星级旁边的自由文本，按资源库分别保存，
//! 既不属于某个媒体项，也不在多个资源库之间共享。

/// 评分备注保留的最大长度（UTF-16 码元）；更长的输入在保存时会被截断。
pub const MAX_LENGTH: usize = 2000;

/// 清理评分备注并限制其长度，使存入资源库存储的值总能适配备注弹窗和工具提示。
///
/// 与旧版一致，先去掉首尾空白，再限制到 [`MAX_LENGTH`]。结果为空表示「无备注」。
/// 旧版 `Normalize(string?)` 接受 `null`，这里用 `None` 表示缺失。
///
/// 边界说明：旧版按 UTF-16 码元截断，可能把补充平面字符的代理对切成两半；
/// Rust 字符串必须为有效 UTF-8，不能保存孤立代理项，因此这里在不超过
/// [`MAX_LENGTH`] 个 UTF-16 码元的前提下只保留完整字符。对 BMP 字符（包括中文）
/// 与旧版结果完全一致。
pub fn normalize(note: Option<&str>) -> String {
    let trimmed = note.unwrap_or("").trim();

    if trimmed.encode_utf16().count() <= MAX_LENGTH {
        return trimmed.to_owned();
    }

    let mut units = 0usize;
    let mut end = 0usize;

    for (index, character) in trimmed.char_indices() {
        let next = units + character.len_utf16();
        if next > MAX_LENGTH {
            break;
        }
        units = next;
        end = index + character.len_utf8();
    }

    trimmed[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::{MAX_LENGTH, normalize};

    #[test]
    fn normalize_trims_outer_whitespace() {
        assert_eq!(
            normalize(Some("  用来记录值得收藏的片子 \r\n")),
            "用来记录值得收藏的片子"
        );
    }

    #[test]
    fn normalize_keeps_inner_line_breaks() {
        assert_eq!(normalize(Some(" 第一行\n第二行 ")), "第一行\n第二行");
    }

    #[test]
    fn normalize_truncates_long_notes() {
        let note = "评".repeat(MAX_LENGTH + 25);

        let normalized = normalize(Some(&note));

        assert_eq!(normalized.chars().count(), MAX_LENGTH);
        assert_eq!(normalized, "评".repeat(MAX_LENGTH));
    }

    #[test]
    fn missing_note_normalizes_to_empty() {
        assert_eq!(normalize(None), "");
        assert_eq!(normalize(Some("   ")), "");
    }

    #[test]
    fn a_note_at_the_maximum_length_is_kept() {
        let note = "评".repeat(MAX_LENGTH);

        assert_eq!(normalize(Some(&note)), note);
    }

    #[test]
    fn whitespace_is_trimmed_before_truncation() {
        let note = format!("  {}  ", "a".repeat(MAX_LENGTH + 10));

        assert_eq!(normalize(Some(&note)), "a".repeat(MAX_LENGTH));
    }

    #[test]
    fn supplementary_characters_are_never_split() {
        // 每个 emoji 占 2 个 UTF-16 码元：最多保留 1000 个。
        let thousand = "😀".repeat(1000);
        assert_eq!(normalize(Some(&thousand)), thousand);

        let thousand_and_one = "😀".repeat(1001);
        assert_eq!(normalize(Some(&thousand_and_one)), thousand);

        // 1999 个 BMP 字符之后，再放一个占 2 个码元的字符会超过 2000，因此停在 1999。
        let mixed = format!("{}😀tail", "a".repeat(1999));
        assert_eq!(normalize(Some(&mixed)), "a".repeat(1999));
    }

    #[test]
    fn unicode_whitespace_is_trimmed() {
        assert_eq!(normalize(Some("\u{3000}备注\u{00a0}")), "备注");
    }
}
