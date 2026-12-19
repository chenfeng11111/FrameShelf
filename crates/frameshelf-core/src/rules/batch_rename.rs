//! 用同一个输入名字为一组文件重命名的命名规则。
//!
//! 与 Windows 资源管理器的多选重命名一致：选中两个及以上文件时，输入的名字作为前缀，每个文件
//! 按给定顺序编号为 `" (1)"`、`" (2)"`……，各自保留原有扩展名。编号不补零；若输入的名字本身
//! 已以括号编号结尾（例如 `"Holiday (7)"`），则从该编号继续递增。单个文件则保持输入的名字不变，
//! 与在资源管理器中重命名单个文件相同。
//!
//! 新名字按文件实际重命名的顺序规划。仍被批内其他文件占用的名字会被跳过，而较早文件刚刚让出的
//! 名字可以复用。这也避免了批内某个文件被改名成另一个尚未移动的文件的名字：记录中的路径是唯一
//! 的，这种重名会在批量处理中途破坏数据库更新。

use std::collections::{HashMap, HashSet};
use std::fmt;

/// 输入名字末尾编号所允许的位数，可保证该编号不会超出 `i32` 范围。
const MAX_NUMBER_DIGITS: usize = 9;

/// 批内的一个文件：它所在的文件夹和当前文件名。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    /// 文件所在的文件夹。
    pub folder: String,
    /// 当前文件名（含扩展名）。
    pub file_name: String,
}

impl Source {
    /// 创建一个批内文件。
    pub fn new(folder: impl Into<String>, file_name: impl Into<String>) -> Self {
        Self {
            folder: folder.into(),
            file_name: file_name.into(),
        }
    }
}

/// 某个源文件将获得的名字；与 [`Source`] 列表按索引对齐。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    /// 文件所在的文件夹（与源文件相同）。
    pub folder: String,
    /// 规划出的新文件名。
    pub file_name: String,
}

/// 计算批量重命名目标时的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchRenameError {
    /// 从起始编号一直递增到 `i32::MAX` 仍找不到可用编号。
    ///
    /// 对应旧版抛出的 `InvalidOperationException`，错误文本保持一致：
    /// `无法为“{stem}”找到可用的编号。`
    NoAvailableNumber {
        /// 输入名字去掉括号编号后的主干。
        stem: String,
    },
}

impl fmt::Display for BatchRenameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAvailableNumber { stem } => {
                write!(formatter, "无法为“{stem}”找到可用的编号。")
            }
        }
    }
}

impl std::error::Error for BatchRenameError {}

/// 用同一个名字批量重命名资源库文件的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchRenameResult {
    /// 已在磁盘上重命名、且记录已更新的文件。
    pub renamed_count: usize,
    /// 因属于资源库之外的外部引用而保持原样的条目。
    pub skipped_count: usize,
    /// 无法重命名的文件，例如因为文件已从磁盘上丢失。
    pub failed_count: usize,
    /// 失败原因。
    pub errors: Vec<String>,
}

/// 按给定顺序计算 `sources` 的新名字。
///
/// `folder_entries` 保存每个文件夹当前条目的名字（文件和目录，按文件夹名忽略大小写归并）；
/// 仍在使用中的名字会被跳过。`base_name` 会先去掉首尾空白（旧版中 `null` 等同于空字符串）。
///
/// 旧版在无法找到可用编号时抛出 `InvalidOperationException`，这里改为返回
/// [`BatchRenameError::NoAvailableNumber`]。
pub fn build_targets(
    sources: &[Source],
    base_name: &str,
    folder_entries: &HashMap<String, Vec<String>>,
) -> Result<Vec<Target>, BatchRenameError> {
    let mut targets = Vec::with_capacity(sources.len());

    if sources.is_empty() {
        return Ok(targets);
    }

    let name = base_name.trim();

    if let [only] = sources {
        targets.push(Target {
            folder: only.folder.clone(),
            file_name: format!("{name}{}", extension(&only.file_name)),
        });
        return Ok(targets);
    }

    // 规划批处理的过程中，文件夹里的条目会不断变化：被重命名的文件放弃旧名字并占用新名字，
    // 因此后面的文件可以移入刚被腾出的名字。
    let mut occupied = build_occupied_names(folder_entries);

    // 输入的名字若形如 "Holiday (7)"，则从 7 继续编号；其他情况从 1 开始，
    // 以保证批内每个文件都带编号。
    let mut stem = name.to_owned();
    let mut number = 1_i32;

    if let Some((typed_stem, typed_number)) = try_parse_trailing_number(name) {
        stem = typed_stem;
        number = typed_number;
    }

    for source in sources {
        let extension = extension(&source.file_name);
        let (current, candidate) = next_available(&occupied, source, &stem, extension, number)?;

        assign(&mut occupied, source, &candidate);
        targets.push(Target {
            folder: source.folder.clone(),
            file_name: candidate,
        });
        number = if current == i32::MAX {
            current
        } else {
            current + 1
        };
    }

    Ok(targets)
}

/// 从 `number` 开始寻找该源文件可用的编号与名字。
fn next_available(
    occupied: &HashMap<String, HashSet<String>>,
    source: &Source,
    stem: &str,
    extension: &str,
    number: i32,
) -> Result<(i32, String), BatchRenameError> {
    let mut current = number;
    let mut candidate = numbered_name(stem, current, extension);

    while is_taken(occupied, &source.folder, &candidate) {
        if current == i32::MAX {
            return Err(BatchRenameError::NoAvailableNumber {
                stem: stem.to_owned(),
            });
        }

        current += 1;
        candidate = numbered_name(stem, current, extension);
    }

    Ok((current, candidate))
}

/// 读取形如 `"Holiday (7)"` 的名字并返回其主干和编号，以便批处理从该编号继续递增。
///
/// 不带此类后缀的名字返回 `None`。旧版用 `out` 参数返回主干与编号；这里用 [`Option`] 表达
/// 是否匹配。旧版传入 `null` 等同于空字符串，同样不匹配。
pub fn try_parse_trailing_number(name: &str) -> Option<(String, i32)> {
    let bytes = name.as_bytes();

    if bytes.last() != Some(&b')') {
        return None;
    }

    let close_index = bytes.len() - 1;
    let mut digit_start = close_index;

    while digit_start > 0 && bytes[digit_start - 1].is_ascii_digit() {
        digit_start -= 1;
    }

    let digit_count = close_index - digit_start;

    if digit_count == 0 || digit_count > MAX_NUMBER_DIGITS {
        return None;
    }

    if digit_start == 0 || bytes[digit_start - 1] != b'(' {
        return None;
    }

    let open_index = digit_start - 1;

    if open_index == 0 {
        return None;
    }

    let before_open = &name[..open_index];
    let last_before_open = before_open.chars().next_back()?;

    if !last_before_open.is_whitespace() {
        return None;
    }

    let stem = before_open.trim_end();

    if stem.is_empty() {
        return None;
    }

    let number = name[digit_start..close_index].parse::<i32>().ok()?;

    Some((stem.to_owned(), number))
}

/// 每个文件夹当前已被占用的名字（统一转为小写，模拟 `StringComparer.OrdinalIgnoreCase`）；
/// 选中的文件也包含在内。
fn build_occupied_names(
    folder_entries: &HashMap<String, Vec<String>>,
) -> HashMap<String, HashSet<String>> {
    let mut occupied: HashMap<String, HashSet<String>> = HashMap::new();

    for (folder, names) in folder_entries {
        let entries = occupied.entry(folder.to_lowercase()).or_default();

        for name in names {
            if !name.is_empty() {
                entries.insert(name.to_lowercase());
            }
        }
    }

    occupied
}

/// 当另一个条目当前占用了 `candidate` 时返回 `true`。源文件自身的名字也计入，
/// 因此带编号的名字会跳过批内某个文件仍占用的编号。
fn is_taken(occupied: &HashMap<String, HashSet<String>>, folder: &str, candidate: &str) -> bool {
    occupied
        .get(&folder.to_lowercase())
        .is_some_and(|names| names.contains(&candidate.to_lowercase()))
}

/// 给源文件写入新名字，使较早文件腾出的名字可以被复用。
fn assign(occupied: &mut HashMap<String, HashSet<String>>, source: &Source, candidate: &str) {
    let entries = occupied.entry(source.folder.to_lowercase()).or_default();

    entries.remove(&source.file_name.to_lowercase());
    entries.insert(candidate.to_lowercase());
}

fn numbered_name(stem: &str, number: i32, extension: &str) -> String {
    format!("{stem} ({number}){extension}")
}

/// 与 Windows 上 .NET 的 `Path.GetExtension` 行为一致的扩展名提取（包含前导点）。
fn extension(file_name: &str) -> &str {
    let bytes = file_name.as_bytes();
    let Some(last) = bytes.len().checked_sub(1) else {
        return "";
    };

    let mut index = bytes.len();

    while index > 0 {
        index -= 1;

        match bytes[index] {
            b'.' => {
                return if index != last {
                    &file_name[index..]
                } else {
                    ""
                };
            }
            b'\\' | b'/' => return "",
            _ => {}
        }
    }

    ""
}

#[cfg(test)]
mod tests {
    use super::{
        BatchRenameError, BatchRenameResult, Source, Target, build_targets,
        try_parse_trailing_number,
    };
    use std::collections::HashMap;

    fn build(sources: &[Source], base_name: &str, entries: &[&str]) -> Vec<Target> {
        build_in_folder(sources, base_name, "照片", entries)
    }

    fn build_in_folder(
        sources: &[Source],
        base_name: &str,
        folder: &str,
        entries: &[&str],
    ) -> Vec<Target> {
        let mut folder_entries = HashMap::new();
        folder_entries.insert(
            folder.to_owned(),
            entries.iter().map(|entry| (*entry).to_owned()).collect(),
        );

        build_targets(sources, base_name, &folder_entries).expect("targets should be planned")
    }

    fn names(targets: &[Target]) -> Vec<&str> {
        targets
            .iter()
            .map(|target| target.file_name.as_str())
            .collect()
    }

    #[test]
    fn a_single_file_keeps_the_typed_name() {
        let targets = build(&[Source::new("照片", "a.jpg")], "假期", &["a.jpg"]);

        assert_eq!(names(&targets), vec!["假期.jpg"]);
    }

    #[test]
    fn several_files_are_numbered_from_one_in_the_given_order() {
        let targets = build(
            &[
                Source::new("照片", "a.jpg"),
                Source::new("照片", "b.jpg"),
                Source::new("照片", "c.jpg"),
            ],
            "假期",
            &["a.jpg", "b.jpg", "c.jpg"],
        );

        assert_eq!(
            names(&targets),
            vec!["假期 (1).jpg", "假期 (2).jpg", "假期 (3).jpg"]
        );
    }

    #[test]
    fn every_file_keeps_its_own_extension() {
        let targets = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.mp4")],
            "假期",
            &["a.jpg", "b.mp4"],
        );

        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (2).mp4"]);
    }

    #[test]
    fn the_numbers_are_not_zero_padded() {
        let sources = (0..12)
            .map(|index| Source::new("照片", format!("photo{index}.jpg")))
            .collect::<Vec<_>>();
        let entries = sources
            .iter()
            .map(|source| source.file_name.clone())
            .collect::<Vec<_>>();
        let mut folder_entries = HashMap::new();
        folder_entries.insert("照片".to_owned(), entries);
        let targets = build_targets(&sources, "假期", &folder_entries).unwrap();

        assert_eq!(targets[0].file_name, "假期 (1).jpg");
        assert_eq!(targets[8].file_name, "假期 (9).jpg");
        assert_eq!(targets[11].file_name, "假期 (12).jpg");
    }

    #[test]
    fn a_typed_trailing_number_continues_the_sequence() {
        let targets = build(
            &[
                Source::new("照片", "a.jpg"),
                Source::new("照片", "b.jpg"),
                Source::new("照片", "c.jpg"),
            ],
            "假期 (7)",
            &["a.jpg", "b.jpg", "c.jpg"],
        );

        assert_eq!(
            names(&targets),
            vec!["假期 (7).jpg", "假期 (8).jpg", "假期 (9).jpg"]
        );
    }

    #[test]
    fn an_existing_file_name_is_skipped() {
        let targets = build(
            &[
                Source::new("照片", "a.jpg"),
                Source::new("照片", "b.jpg"),
                Source::new("照片", "c.jpg"),
            ],
            "假期",
            &["假期 (1).jpg", "假期 (3).jpg", "a.jpg", "b.jpg", "c.jpg"],
        );

        assert_eq!(
            names(&targets),
            vec!["假期 (2).jpg", "假期 (4).jpg", "假期 (5).jpg"]
        );
    }

    #[test]
    fn an_existing_unnumbered_file_does_not_shift_the_numbering() {
        let targets = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.jpg")],
            "假期",
            &["假期.jpg", "假期 (2).jpg", "a.jpg", "b.jpg"],
        );

        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (3).jpg"]);
    }

    #[test]
    fn a_taken_number_is_skipped_but_the_sequence_stays_consecutive() {
        let targets = build(
            &[
                Source::new("照片", "a.jpg"),
                Source::new("照片", "b.jpg"),
                Source::new("照片", "c.jpg"),
            ],
            "假期",
            &["假期 (2).jpg", "a.jpg", "b.jpg", "c.jpg"],
        );

        assert_eq!(
            names(&targets),
            vec!["假期 (1).jpg", "假期 (3).jpg", "假期 (4).jpg"]
        );
    }

    #[test]
    fn a_typed_starting_number_that_is_taken_moves_on() {
        let targets = build(
            &[
                Source::new("照片", "a.jpg"),
                Source::new("照片", "b.jpg"),
                Source::new("照片", "c.jpg"),
            ],
            "假期 (7)",
            &["假期 (7).jpg", "a.jpg", "b.jpg", "c.jpg"],
        );

        assert_eq!(
            names(&targets),
            vec!["假期 (8).jpg", "假期 (9).jpg", "假期 (10).jpg"]
        );
    }

    #[test]
    fn a_file_named_like_the_typed_name_is_numbered_too() {
        let targets = build(
            &[
                Source::new("照片", "假期.jpg"),
                Source::new("照片", "a.jpg"),
            ],
            "假期",
            &["假期.jpg", "a.jpg"],
        );

        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (2).jpg"]);
    }

    #[test]
    fn numbers_still_held_by_a_waiting_file_are_skipped() {
        let targets = build(
            &[
                Source::new("照片", "假期.jpg"),
                Source::new("照片", "假期 (2).jpg"),
            ],
            "假期",
            &["假期.jpg", "假期 (2).jpg"],
        );

        // 文件按顺序重命名：轮到第二个文件时，它仍占用着 (2)，因此
        // 它会继续用到 (3)，而不是停留在原处。
        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (3).jpg"]);
    }

    #[test]
    fn a_name_freed_by_an_earlier_file_is_reused() {
        let targets = build(
            &[
                Source::new("照片", "a (2).jpg"),
                Source::new("照片", "b.jpg"),
            ],
            "a",
            &["a (2).jpg", "b.jpg"],
        );

        // 第一个文件腾出了 (2)，第二个文件就能使用它：序列中没有空缺。
        assert_eq!(names(&targets), vec!["a (1).jpg", "a (2).jpg"]);
    }

    #[test]
    fn existing_names_are_compared_without_case() {
        let targets = build(
            &[Source::new("照片", "x.jpg"), Source::new("照片", "y.jpg")],
            "Holiday",
            &["Holiday (1).JPG", "Holiday.JPG", "x.jpg", "y.jpg"],
        );

        assert_eq!(names(&targets), vec!["Holiday (2).jpg", "Holiday (3).jpg"]);
    }

    #[test]
    fn the_numbers_continue_even_across_folders() {
        let mut folder_entries = HashMap::new();
        folder_entries.insert(
            "A".to_owned(),
            vec!["假期 (1).jpg".to_owned(), "x.jpg".to_owned()],
        );
        folder_entries.insert("B".to_owned(), vec!["y.jpg".to_owned()]);

        let targets = build_targets(
            &[Source::new("A", "x.jpg"), Source::new("B", "y.jpg")],
            "假期",
            &folder_entries,
        )
        .unwrap();

        assert_eq!(names(&targets), vec!["假期 (2).jpg", "假期 (3).jpg"]);
        assert_eq!(
            targets
                .iter()
                .map(|target| target.folder.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "B"]
        );
    }

    #[test]
    fn a_parenthesised_name_without_a_space_is_not_a_number() {
        let targets = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.jpg")],
            "假期(7)",
            &["a.jpg", "b.jpg"],
        );

        assert_eq!(names(&targets), vec!["假期(7) (1).jpg", "假期(7) (2).jpg"]);
    }

    #[test]
    fn a_single_file_with_a_trailing_number_keeps_the_typed_name() {
        let targets = build(&[Source::new("照片", "a.jpg")], "假期 (7)", &["a.jpg"]);

        assert_eq!(names(&targets), vec!["假期 (7).jpg"]);
    }

    #[test]
    fn no_sources_produce_no_names() {
        let targets = build(&[], "假期", &[]);

        assert!(targets.is_empty());
    }

    #[test]
    fn trailing_numbers_are_read_like_explorer_does() {
        for (name, expected) in [
            ("假期 (7)", Some(("假期", 7))),
            ("假期 (0)", Some(("假期", 0))),
            ("假期  (7)", Some(("假期", 7))),
            ("假期(7)", None),
            ("假期 (7) 副本", None),
            ("(7)", None),
        ] {
            assert_eq!(
                try_parse_trailing_number(name)
                    .as_ref()
                    .map(|(stem, number)| (stem.as_str(), *number)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn trailing_number_parsing_covers_edge_cases() {
        assert_eq!(try_parse_trailing_number(""), None);
        assert_eq!(try_parse_trailing_number(" "), None);
        assert_eq!(try_parse_trailing_number(" (7)"), None);
        assert_eq!(try_parse_trailing_number("假期 (7) "), None);
        assert_eq!(
            try_parse_trailing_number("假期 (07)"),
            Some(("假期".into(), 7))
        );
        assert_eq!(
            try_parse_trailing_number("假期 (000000007)"),
            Some(("假期".into(), 7))
        );
        assert_eq!(
            try_parse_trailing_number("假期 (999999999)"),
            Some(("假期".into(), 999_999_999))
        );
        assert_eq!(try_parse_trailing_number("假期 (1000000000)"), None);
        assert_eq!(try_parse_trailing_number("假期 (-7)"), None);
        assert_eq!(try_parse_trailing_number("假期 (7.5)"), None);
        assert_eq!(try_parse_trailing_number("a\t(7)"), Some(("a".into(), 7)));
        assert_eq!(try_parse_trailing_number(" a (7)"), Some((" a".into(), 7)));
        assert_eq!(
            try_parse_trailing_number("a (1) (2)"),
            Some(("a (1)".into(), 2))
        );
        assert_eq!(
            try_parse_trailing_number("假期\u{3000}(7)"),
            Some(("假期".into(), 7))
        );
    }

    #[test]
    fn base_name_is_trimmed_for_single_and_multiple_files() {
        let single = build(&[Source::new("照片", "a.jpg")], "  假期  ", &["a.jpg"]);
        assert_eq!(names(&single), vec!["假期.jpg"]);

        let multiple = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.jpg")],
            "  假期  ",
            &["a.jpg", "b.jpg"],
        );
        assert_eq!(names(&multiple), vec!["假期 (1).jpg", "假期 (2).jpg"]);
    }

    #[test]
    fn empty_base_name_follows_legacy_behaviour() {
        let single = build(&[Source::new("照片", "a.jpg")], "   ", &["a.jpg"]);
        assert_eq!(names(&single), vec![".jpg"]);

        let multiple = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.jpg")],
            "",
            &["a.jpg", "b.jpg"],
        );
        assert_eq!(names(&multiple), vec![" (1).jpg", " (2).jpg"]);
    }

    #[test]
    fn folders_are_matched_without_case() {
        let mut folder_entries = HashMap::new();
        folder_entries.insert(
            "Photos".to_owned(),
            vec![
                "Holiday (1).JPG".to_owned(),
                "x.jpg".to_owned(),
                "y.jpg".to_owned(),
            ],
        );

        let targets = build_targets(
            &[
                Source::new("PHOTOS", "x.jpg"),
                Source::new("photos", "y.jpg"),
            ],
            "holiday",
            &folder_entries,
        )
        .unwrap();

        assert_eq!(names(&targets), vec!["holiday (2).jpg", "holiday (3).jpg"]);
        assert_eq!(targets[0].folder, "PHOTOS");
        assert_eq!(targets[1].folder, "photos");
    }

    #[test]
    fn entries_in_other_folders_do_not_occupy_the_target_folder() {
        let mut folder_entries = HashMap::new();
        folder_entries.insert(
            "A".to_owned(),
            vec!["假期 (1).jpg".to_owned(), "a.jpg".to_owned()],
        );
        folder_entries.insert("B".to_owned(), vec!["b.jpg".to_owned()]);

        let targets = build_targets(
            &[Source::new("B", "b.jpg"), Source::new("B", "c.jpg")],
            "假期",
            &folder_entries,
        )
        .unwrap();

        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (2).jpg"]);
    }

    #[test]
    fn empty_folder_entries_are_ignored() {
        let targets = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.jpg")],
            "假期",
            &["", "a.jpg", "", "b.jpg"],
        );

        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (2).jpg"]);
    }

    #[test]
    fn missing_folder_entries_are_treated_as_empty() {
        let targets = build_targets(
            &[
                Source::new("新文件夹", "a.jpg"),
                Source::new("新文件夹", "b.jpg"),
            ],
            "假期",
            &HashMap::new(),
        )
        .unwrap();

        assert_eq!(names(&targets), vec!["假期 (1).jpg", "假期 (2).jpg"]);
    }

    #[test]
    fn extensions_follow_windows_path_rules() {
        let targets = build(
            &[
                Source::new("照片", "archive.tar.gz"),
                Source::new("照片", "no-extension"),
                Source::new("照片", ".jpg"),
                Source::new("照片", "trailing."),
            ],
            "假期",
            &[],
        );

        assert_eq!(
            names(&targets),
            vec!["假期 (1).gz", "假期 (2)", "假期 (3).jpg", "假期 (4)"]
        );
    }

    #[test]
    fn single_file_without_extension_or_with_dot_name_keeps_expected_extension() {
        let no_extension = build(&[Source::new("照片", "a")], "假期", &[]);
        assert_eq!(names(&no_extension), vec!["假期"]);

        let dot_name = build(&[Source::new("照片", ".jpg")], "假期", &[]);
        assert_eq!(names(&dot_name), vec!["假期.jpg"]);
    }

    #[test]
    fn trailing_number_continues_from_zero() {
        let targets = build(
            &[Source::new("照片", "a.jpg"), Source::new("照片", "b.jpg")],
            "假期 (0)",
            &["a.jpg", "b.jpg"],
        );

        assert_eq!(names(&targets), vec!["假期 (0).jpg", "假期 (1).jpg"]);
    }

    #[test]
    fn error_message_matches_the_legacy_exception() {
        let error = BatchRenameError::NoAvailableNumber {
            stem: "假期".to_owned(),
        };

        assert_eq!(error.to_string(), "无法为“假期”找到可用的编号。");
    }

    #[test]
    fn unavailable_number_at_the_i32_limit_reports_an_error() {
        let source = Source::new("照片", "a.jpg");
        let mut occupied = std::collections::HashSet::new();
        occupied.insert("假期 (2147483647).jpg".to_owned());
        let mut occupied_by_folder = HashMap::new();
        occupied_by_folder.insert("照片".to_owned(), occupied);

        let error = super::next_available(&occupied_by_folder, &source, "假期", ".jpg", i32::MAX)
            .unwrap_err();

        assert_eq!(
            error,
            BatchRenameError::NoAvailableNumber {
                stem: "假期".to_owned()
            }
        );
    }

    #[test]
    fn available_number_at_the_i32_limit_is_used_and_saturates() {
        let source = Source::new("照片", "a.jpg");
        let (current, candidate) =
            super::next_available(&HashMap::new(), &source, "假期", ".jpg", i32::MAX).unwrap();

        assert_eq!(current, i32::MAX);
        assert_eq!(candidate, "假期 (2147483647).jpg");
    }

    #[test]
    fn batch_rename_result_defaults_to_empty() {
        let result = BatchRenameResult::default();

        assert_eq!(result.renamed_count, 0);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());
    }
}
