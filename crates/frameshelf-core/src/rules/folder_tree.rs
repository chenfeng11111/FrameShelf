//! 应用内所有文件夹树共用的展示规则。
//!
//! 同级文件夹按名称以自然排序列出，树默认全部折叠，只展开通往当前选中项的路径。只有主窗口的
//! 顶层文件夹可以遵循通过「置顶」记录的手动顺序；更深的层级以及每个弹窗中的树都保持名称顺序。
//! 把规则集中在此处，可保证主窗口的文件夹树与弹窗（例如「移动到」）中的文件夹树外观一致。
//!
//! 旧版规则操作界面节点 `FolderNodeViewModel`。核心规则 crate 不依赖界面，因此这里定义纯数据
//! 的 [`FolderNode`]；名称比较通过 [`NameComparer`] 注入，不写死具体比较器。

use super::natural_sort::NameComparer;
use std::collections::{HashMap, HashSet};
use std::fmt;

// 位置类型与排序方式直接使用 `models` 中的定义，这里只做 re-export，方便规则的使用方按旧版习惯引用。
pub use crate::models::{FolderSortMode, MediaLocationKind};

/// 文件夹树中的一个纯数据节点。
///
/// 对应旧版的 `FolderNodeViewModel`，去掉界面相关的选择状态与通知回调，只保留树规则需要的字段：
/// - `label`：显示名称；
/// - `folder`：文件夹路径；「全部媒体」根节点与「外部引用」节点为 `None`；
/// - `location_kind`：位置类型；「全部媒体」节点为 `None`；
/// - `children`：子节点；
/// - `is_expanded`：是否展开，默认 `false`（树默认全部折叠）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderNode {
    /// 显示名称。
    pub label: String,
    /// 文件夹路径；不对应具体文件夹的节点为 `None`。
    pub folder: Option<String>,
    /// 位置类型；「全部媒体」节点为 `None`。
    pub location_kind: Option<MediaLocationKind>,
    /// 子节点。
    pub children: Vec<FolderNode>,
    /// 是否展开。
    pub is_expanded: bool,
}

impl FolderNode {
    /// 创建一个折叠的节点，`children` 为空。
    pub fn new(
        label: impl Into<String>,
        folder: Option<&str>,
        location_kind: Option<MediaLocationKind>,
    ) -> Self {
        Self {
            label: label.into(),
            folder: folder.map(str::to_owned),
            location_kind,
            children: Vec::new(),
            is_expanded: false,
        }
    }
}

/// 操作文件夹手动顺序时的参数错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderTreeError {
    /// 传入的文件夹名为空或只包含空白（旧版抛出 `ArgumentException`）。
    EmptyFolderName,
}

impl fmt::Display for FolderTreeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFolderName => write!(formatter, "文件夹名称不能为空。"),
        }
    }
}

impl std::error::Error for FolderTreeError {}

/// 同级文件夹始终按名称排列，使用注入的自然排序（例如「2月」排在「10月」之前）。
///
/// 旧版返回惰性排序序列；这里返回新列表，保持稳定排序（名称比较相等时保留输入顺序）。
pub fn order_by_name(nodes: &[FolderNode], comparer: &dyn NameComparer) -> Vec<FolderNode> {
    let mut ordered = nodes.to_vec();

    ordered.sort_by(|left, right| comparer.compare(&left.label, &right.label));

    ordered
}

/// 当文件夹直接位于资源库根目录之下时为 `true`。只有这些文件夹可以置顶；更深层级的文件夹
/// 始终遵循名称顺序。
///
/// 与旧版一致：位置类型必须是 [`MediaLocationKind::Library`]，路径非空且不含 `\`。
pub fn is_top_level_library_folder(node: &FolderNode) -> bool {
    node.location_kind == Some(MediaLocationKind::Library)
        && node
            .folder
            .as_deref()
            .is_some_and(|folder| !folder.is_empty() && !folder.contains('\\'))
}

/// 对顶层资源库文件夹排序。手动模式下，已记录的文件夹按记录顺序排在最前，没有记录位置的
/// 文件夹按名称排在后面；名称模式下所有文件夹都按名称排序。子文件夹不受影响。
///
/// `manual_order` 中的条目会先去掉首尾空白并忽略空白项，重复条目以第一次出现的位置为准；
/// 路径比较忽略大小写（与旧版 `StringComparer.OrdinalIgnoreCase` 一致）。旧版允许传入
/// `null` 手动顺序，这里传入空切片即可，效果与名称模式相同。
pub fn order_top_level(
    nodes: &[FolderNode],
    mode: FolderSortMode,
    manual_order: &[String],
    comparer: &dyn NameComparer,
) -> Vec<FolderNode> {
    if mode != FolderSortMode::Manual || manual_order.is_empty() {
        return order_by_name(nodes, comparer);
    }

    let positions = create_positions(manual_order);
    let mut ordered = nodes.to_vec();

    ordered.sort_by(|left, right| {
        position_of(left, &positions)
            .cmp(&position_of(right, &positions))
            .then_with(|| comparer.compare(&left.label, &right.label))
    });

    ordered
}

/// 把 `folder` 移到 `order` 的最前面，并保持其他所有文件夹的相对顺序；列表中缺失的文件夹
/// 会补到末尾（实际上就是直接放到最前）。
///
/// 文件夹比较忽略大小写；所有与 `folder` 相同的已有条目都会被移除。旧版对空或纯空白的
/// `folder` 抛出 `ArgumentException`，这里返回 [`FolderTreeError::EmptyFolderName`]。
pub fn pin_first(order: &[String], folder: &str) -> Result<Vec<String>, FolderTreeError> {
    ensure_folder_name(folder)?;

    let mut result = Vec::with_capacity(order.len() + 1);
    result.push(folder.to_owned());

    for entry in order {
        if !equals_ignore_case(entry, folder) {
            result.push(entry.clone());
        }
    }

    Ok(result)
}

/// 替换已记录顺序中的某一项，并保持其位置不变；结果按忽略大小写去重（保留第一次出现）。
///
/// 旧版对空或纯空白的文件夹名抛出 `ArgumentException`，这里返回
/// [`FolderTreeError::EmptyFolderName`]。
pub fn rename_in_order(
    order: &[String],
    folder: &str,
    renamed_folder: &str,
) -> Result<Vec<String>, FolderTreeError> {
    ensure_folder_name(folder)?;
    ensure_folder_name(renamed_folder)?;

    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(order.len());

    for entry in order {
        let mapped = if equals_ignore_case(entry, folder) {
            renamed_folder
        } else {
            entry.as_str()
        };

        if seen.insert(mapped.to_lowercase()) {
            result.push(mapped.to_owned());
        }
    }

    Ok(result)
}

/// 从已记录顺序中移除一个文件夹；其他文件夹的位置保持不变。
///
/// 文件夹比较忽略大小写，所有匹配的条目都会被移除。旧版对空或纯空白的 `folder` 抛出
/// `ArgumentException`，这里返回 [`FolderTreeError::EmptyFolderName`]。
pub fn remove_from_order(order: &[String], folder: &str) -> Result<Vec<String>, FolderTreeError> {
    ensure_folder_name(folder)?;

    Ok(order
        .iter()
        .filter(|entry| !equals_ignore_case(entry, folder))
        .cloned()
        .collect())
}

/// 把 `parent` 的子节点按名称排序（稳定排序）。
pub fn sort_children(parent: &mut FolderNode, comparer: &dyn NameComparer) {
    if parent.children.len() < 2 {
        return;
    }

    parent
        .children
        .sort_by(|left, right| comparer.compare(&left.label, &right.label));
}

/// 把树中每一组同级节点都按名称排序（不改变根节点列表本身的顺序）。
pub fn sort_all_children(roots: &mut [FolderNode], comparer: &dyn NameComparer) {
    for node in roots {
        sort_children(node, comparer);
        sort_all_children(&mut node.children, comparer);
    }
}

/// 展开 `target` 的所有祖先节点，使该节点可见。
///
/// 旧版按引用相等（`ReferenceEquals`）在树中查找 `target` 并展开通往它的路径。纯数据树无法在
/// 可变借用整棵树的同时持有树内节点的引用，因此这里按节点身份
/// `(label, folder, location_kind)` 查找（忽略 `children` 与 `is_expanded`）；找到时返回
/// `true`，找不到时不修改任何节点并返回 `false`。不会展开 `target` 自身。
pub fn expand_ancestors(roots: &mut [FolderNode], target: &FolderNode) -> bool {
    expand_ancestors_core(roots, target)
}

/// 按深度优先遍历树，父节点先于其子节点。
pub fn enumerate(nodes: &[FolderNode]) -> Vec<&FolderNode> {
    let mut result = Vec::new();

    for node in nodes {
        result.push(node);
        result.extend(enumerate(&node.children));
    }

    result
}

fn expand_ancestors_core(nodes: &mut [FolderNode], target: &FolderNode) -> bool {
    for node in nodes {
        if same_node(node, target) {
            return true;
        }

        if !node.children.is_empty() && expand_ancestors_core(&mut node.children, target) {
            node.is_expanded = true;
            return true;
        }
    }

    false
}

fn same_node(node: &FolderNode, target: &FolderNode) -> bool {
    node.location_kind == target.location_kind
        && node.folder == target.folder
        && node.label == target.label
}

fn create_positions(manual_order: &[String]) -> HashMap<String, usize> {
    let mut positions = HashMap::new();

    for (index, entry) in manual_order.iter().enumerate() {
        let folder = entry.trim();

        if !folder.is_empty() {
            positions.entry(folder.to_lowercase()).or_insert(index);
        }
    }

    positions
}

fn position_of(node: &FolderNode, positions: &HashMap<String, usize>) -> usize {
    node.folder
        .as_deref()
        .filter(|folder| !folder.is_empty())
        .and_then(|folder| positions.get(&folder.to_lowercase()).copied())
        .unwrap_or(usize::MAX)
}

fn ensure_folder_name(folder: &str) -> Result<(), FolderTreeError> {
    if folder.trim().is_empty() {
        Err(FolderTreeError::EmptyFolderName)
    } else {
        Ok(())
    }
}

fn equals_ignore_case(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::super::natural_sort::PortableNaturalComparer;
    use super::{
        FolderNode, FolderSortMode, FolderTreeError, MediaLocationKind, enumerate,
        expand_ancestors, is_top_level_library_folder, order_by_name, order_top_level, pin_first,
        remove_from_order, rename_in_order, sort_all_children, sort_children,
    };

    fn library(label: &str, folder: &str) -> FolderNode {
        FolderNode::new(label, Some(folder), Some(MediaLocationKind::Library))
    }

    fn with_children(mut node: FolderNode, children: Vec<FolderNode>) -> FolderNode {
        node.children = children;
        node
    }

    fn labels(nodes: &[FolderNode]) -> Vec<&str> {
        nodes.iter().map(|node| node.label.as_str()).collect()
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn sorted_labels(nodes: &[FolderNode]) -> Vec<String> {
        labels(nodes).into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn folders_are_sorted_by_name_at_every_level() {
        let comparer = PortableNaturalComparer::new();
        let roots = vec![library("beta", "beta"), library("Alpha", "Alpha")];

        assert_eq!(
            sorted_labels(&order_by_name(&roots, &comparer)),
            vec!["Alpha", "beta"]
        );

        let mut beta = with_children(
            library("beta", "beta"),
            vec![
                library("zulu", "beta\\zulu"),
                library("Alpha", "beta\\Alpha"),
            ],
        );
        sort_children(&mut beta, &comparer);

        assert_eq!(sorted_labels(&beta.children), vec!["Alpha", "zulu"]);
    }

    #[test]
    fn numbers_are_sorted_by_value_at_every_level() {
        let comparer = PortableNaturalComparer::new();
        let roots = vec![library("9", "9"), library("10", "10")];

        assert_eq!(
            sorted_labels(&order_by_name(&roots, &comparer)),
            vec!["9", "10"]
        );

        let mut nine = with_children(
            library("9", "9"),
            vec![
                library("1月", "9\\1月"),
                library("2月", "9\\2月"),
                library("10月", "9\\10月"),
                library("第1章", "9\\第1章"),
                library("第2章", "9\\第2章"),
                library("第10章", "9\\第10章"),
            ],
        );
        sort_children(&mut nine, &comparer);

        assert_eq!(
            sorted_labels(&nine.children),
            vec!["1月", "2月", "10月", "第1章", "第2章", "第10章"]
        );
    }

    #[test]
    fn referenced_folder_roots_are_sorted_as_well() {
        let comparer = PortableNaturalComparer::new();
        let roots = vec![
            FolderNode::new("D:", Some("D:\\照片"), Some(MediaLocationKind::Referenced)),
            FolderNode::new("C:", Some("C:\\照片"), Some(MediaLocationKind::Referenced)),
        ];

        assert_eq!(
            sorted_labels(&order_by_name(&roots, &comparer)),
            vec!["C:", "D:"]
        );
    }

    #[test]
    fn new_nodes_start_collapsed() {
        let node = library("a", "a");

        assert!(!node.is_expanded);
        assert!(node.children.is_empty());
    }

    #[test]
    fn order_by_name_is_stable_for_equal_labels() {
        let comparer = PortableNaturalComparer::new();
        let roots = vec![library("same", "z"), library("same", "a")];

        let ordered = order_by_name(&roots, &comparer);

        assert_eq!(
            ordered
                .iter()
                .map(|node| node.folder.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("z"), Some("a")]
        );
    }

    #[test]
    fn top_level_library_folders_are_the_direct_library_children() {
        assert!(is_top_level_library_folder(&library("Photos", "Photos")));
        assert!(is_top_level_library_folder(&library("Slash", "a/b")));
        assert!(!is_top_level_library_folder(&library("", "")));
        assert!(!is_top_level_library_folder(&library(
            "nested",
            "Photos\\nested"
        )));
        assert!(!is_top_level_library_folder(&FolderNode::new(
            "Referenced",
            Some("Photos"),
            Some(MediaLocationKind::Referenced)
        )));
        assert!(!is_top_level_library_folder(&FolderNode::new(
            "Root", None, None
        )));
        assert!(!is_top_level_library_folder(&FolderNode::new(
            "Folderless",
            Some("Photos"),
            None
        )));
        assert!(!is_top_level_library_folder(&FolderNode::new(
            "Empty folder",
            None,
            Some(MediaLocationKind::Library)
        )));
    }

    #[test]
    fn manual_order_only_applies_to_top_level_folders() {
        let comparer = PortableNaturalComparer::new();
        let roots = vec![
            library("beta", "beta"),
            library("Alpha", "Alpha"),
            library("gamma", "gamma"),
        ];
        let manual_order = strings(&["gamma", "beta"]);

        let ordered = order_top_level(&roots, FolderSortMode::Manual, &manual_order, &comparer);

        // 已记录的文件夹按记录顺序排在前；没有记录位置的文件夹按名称顺序追加在后。
        assert_eq!(sorted_labels(&ordered), vec!["gamma", "beta", "Alpha"]);

        let name_ordered = order_top_level(&roots, FolderSortMode::Name, &manual_order, &comparer);
        assert_eq!(sorted_labels(&name_ordered), vec!["Alpha", "beta", "gamma"]);
    }

    #[test]
    fn manual_order_without_entries_falls_back_to_name_order() {
        let comparer = PortableNaturalComparer::new();
        let roots = vec![library("beta", "beta"), library("Alpha", "Alpha")];

        let ordered = order_top_level(&roots, FolderSortMode::Manual, &[], &comparer);

        assert_eq!(sorted_labels(&ordered), vec!["Alpha", "beta"]);
    }

    #[test]
    fn manual_order_ignores_folders_that_are_no_longer_there() {
        let comparer = PortableNaturalComparer::new();
        let manual_order = strings(&["gone", "beta"]);
        let roots = vec![library("Alpha", "Alpha"), library("beta", "beta")];

        let ordered = order_top_level(&roots, FolderSortMode::Manual, &manual_order, &comparer);

        assert_eq!(sorted_labels(&ordered), vec!["beta", "Alpha"]);
    }

    #[test]
    fn manual_order_matches_paths_without_case_and_trims_entries() {
        let comparer = PortableNaturalComparer::new();
        let manual_order = strings(&["  GAMMA  ", "", "   ", "beta", "BETA", "missing"]);
        let roots = vec![
            library("Alpha", "Alpha"),
            library("beta", "beta"),
            library("gamma", "gamma"),
        ];

        let ordered = order_top_level(&roots, FolderSortMode::Manual, &manual_order, &comparer);

        // 重复的 beta 以第一次出现的位置为准，空白项被忽略。
        assert_eq!(sorted_labels(&ordered), vec!["gamma", "beta", "Alpha"]);
    }

    #[test]
    fn manual_order_leaves_children_untouched() {
        let comparer = PortableNaturalComparer::new();
        let manual_order = strings(&["gamma", "beta"]);
        let beta = with_children(
            library("beta", "beta"),
            vec![
                library("zulu", "beta\\zulu"),
                library("Alpha", "beta\\Alpha"),
            ],
        );
        let roots = vec![library("Alpha", "Alpha"), beta, library("gamma", "gamma")];

        let ordered = order_top_level(&roots, FolderSortMode::Manual, &manual_order, &comparer);
        let beta = ordered
            .iter()
            .find(|node| node.folder.as_deref() == Some("beta"))
            .unwrap();

        assert_eq!(sorted_labels(&beta.children), vec!["zulu", "Alpha"]);
    }

    #[test]
    fn nodes_without_a_folder_are_placed_after_manual_entries() {
        let comparer = PortableNaturalComparer::new();
        let manual_order = strings(&["beta"]);
        let roots = vec![
            FolderNode::new("全部媒体", None, None),
            library("beta", "beta"),
            library("Alpha", "Alpha"),
        ];

        let ordered = order_top_level(&roots, FolderSortMode::Manual, &manual_order, &comparer);

        assert_eq!(sorted_labels(&ordered), vec!["beta", "Alpha", "全部媒体"]);
    }

    #[test]
    fn pinning_moves_the_folder_to_the_top_and_keeps_the_other_order() {
        let order = strings(&["Alpha", "beta", "gamma"]);

        let pinned = pin_first(&order, "gamma").unwrap();
        assert_eq!(pinned, strings(&["gamma", "Alpha", "beta"]));

        let pinned_again = pin_first(&pinned, "gamma").unwrap();
        assert_eq!(pinned_again, strings(&["gamma", "Alpha", "beta"]));
    }

    #[test]
    fn pinning_keeps_the_manual_order_of_the_rest_of_the_folders() {
        let order = strings(&["beta", "Alpha"]);

        assert_eq!(
            pin_first(&order, "gamma").unwrap(),
            strings(&["gamma", "beta", "Alpha"])
        );
    }

    #[test]
    fn pinning_compares_without_case_and_can_prepend_missing_folders() {
        assert_eq!(
            pin_first(&strings(&["Gamma", "alpha", "GAMMA"]), "gamma").unwrap(),
            strings(&["gamma", "alpha"])
        );
        assert_eq!(pin_first(&[], "alpha").unwrap(), strings(&["alpha"]));
    }

    #[test]
    fn pinning_rejects_empty_folder_names() {
        let order = strings(&["Alpha"]);

        assert_eq!(pin_first(&order, ""), Err(FolderTreeError::EmptyFolderName));
        assert_eq!(
            pin_first(&order, "   "),
            Err(FolderTreeError::EmptyFolderName)
        );
        assert_eq!(
            pin_first(&order, "\t\n"),
            Err(FolderTreeError::EmptyFolderName)
        );
    }

    #[test]
    fn renaming_a_recorded_folder_keeps_its_position() {
        let order = strings(&["gamma", "beta"]);

        assert_eq!(
            rename_in_order(&order, "gamma", "zzz").unwrap(),
            strings(&["zzz", "beta"])
        );
    }

    #[test]
    fn renaming_compares_without_case_and_deduplicates() {
        let order = strings(&["Gamma", "beta", "gamma"]);

        assert_eq!(
            rename_in_order(&order, "gamma", "zzz").unwrap(),
            strings(&["zzz", "beta"])
        );

        let duplicates = strings(&["a", "b"]);
        assert_eq!(
            rename_in_order(&duplicates, "a", "b").unwrap(),
            strings(&["b"])
        );
        assert_eq!(
            rename_in_order(&duplicates, "a", "A").unwrap(),
            strings(&["A", "b"])
        );
    }

    #[test]
    fn renaming_a_missing_or_empty_order_matches_legacy_behaviour() {
        assert_eq!(
            rename_in_order(&strings(&["a"]), "missing", "renamed").unwrap(),
            strings(&["a"])
        );
        assert_eq!(
            rename_in_order(&[], "a", "b").unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn renaming_rejects_blank_folder_names() {
        let order = strings(&["a"]);

        assert_eq!(
            rename_in_order(&order, "", "b"),
            Err(FolderTreeError::EmptyFolderName)
        );
        assert_eq!(
            rename_in_order(&order, "a", "  "),
            Err(FolderTreeError::EmptyFolderName)
        );
    }

    #[test]
    fn deleting_a_folder_drops_it_from_the_manual_order() {
        let order = strings(&["gamma", "beta", "Alpha"]);

        assert_eq!(
            remove_from_order(&order, "gamma").unwrap(),
            strings(&["beta", "Alpha"])
        );
    }

    #[test]
    fn removing_compares_without_case_and_keeps_other_entries() {
        let order = strings(&["Gamma", "beta", "gamma", "beta"]);

        assert_eq!(
            remove_from_order(&order, "gamma").unwrap(),
            strings(&["beta", "beta"])
        );
        assert_eq!(remove_from_order(&order, "missing").unwrap(), order);
        assert_eq!(remove_from_order(&[], "a").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn removing_rejects_blank_folder_names() {
        assert_eq!(
            remove_from_order(&strings(&["a"]), " "),
            Err(FolderTreeError::EmptyFolderName)
        );
        assert_eq!(
            remove_from_order(&strings(&["a"]), ""),
            Err(FolderTreeError::EmptyFolderName)
        );
    }

    #[test]
    fn sort_children_handles_fewer_than_two_children() {
        let comparer = PortableNaturalComparer::new();
        let mut empty = library("a", "a");
        sort_children(&mut empty, &comparer);
        assert!(empty.children.is_empty());

        let mut single = with_children(library("a", "a"), vec![library("b", "a\\b")]);
        sort_children(&mut single, &comparer);
        assert_eq!(sorted_labels(&single.children), vec!["b"]);
    }

    #[test]
    fn sort_all_children_sorts_every_level_but_not_the_roots() {
        let comparer = PortableNaturalComparer::new();
        let mut roots = vec![
            with_children(
                library("beta", "beta"),
                vec![
                    with_children(
                        library("zulu", "beta\\zulu"),
                        vec![
                            library("10", "beta\\zulu\\10"),
                            library("2", "beta\\zulu\\2"),
                        ],
                    ),
                    library("Alpha", "beta\\Alpha"),
                ],
            ),
            library("Alpha", "Alpha"),
        ];

        sort_all_children(&mut roots, &comparer);

        assert_eq!(sorted_labels(&roots), vec!["beta", "Alpha"]);
        assert_eq!(sorted_labels(&roots[0].children), vec!["Alpha", "zulu"]);
        assert_eq!(
            sorted_labels(&roots[0].children[1].children),
            vec!["2", "10"]
        );
    }

    #[test]
    fn selecting_a_nested_folder_opens_its_ancestors() {
        let target = FolderNode::new("b", Some("a\\b"), Some(MediaLocationKind::Library));
        let mut roots = vec![
            with_children(library("a", "a"), vec![target.clone()]),
            library("z", "z"),
        ];

        assert!(expand_ancestors(&mut roots, &target));
        assert!(roots[0].is_expanded);
        assert!(!roots[0].children[0].is_expanded);
        assert!(!roots[1].is_expanded);
    }

    #[test]
    fn expanding_deep_ancestors_only_touches_the_matching_path() {
        let target = FolderNode::new("c", Some("a\\b\\c"), Some(MediaLocationKind::Library));
        let mut roots = vec![with_children(
            library("a", "a"),
            vec![
                with_children(library("b", "a\\b"), vec![target.clone()]),
                with_children(
                    library("other", "a\\other"),
                    vec![library("leaf", "a\\other\\leaf")],
                ),
            ],
        )];

        assert!(expand_ancestors(&mut roots, &target));
        assert!(roots[0].is_expanded);
        assert!(roots[0].children[0].is_expanded);
        assert!(!roots[0].children[1].is_expanded);
        assert!(!roots[0].children[0].children[0].is_expanded);
    }

    #[test]
    fn expanding_returns_true_for_targets_at_any_level() {
        let mut roots = vec![with_children(library("a", "a"), vec![library("b", "a\\b")])];
        let root_target = roots[0].clone();

        assert!(expand_ancestors(&mut roots, &root_target));
        assert!(!roots[0].is_expanded);
        assert!(!roots[0].children[0].is_expanded);
    }

    #[test]
    fn expanding_a_missing_target_changes_nothing() {
        let mut roots = vec![with_children(library("a", "a"), vec![library("b", "a\\b")])];
        let missing = FolderNode::new("missing", Some("x\\y"), Some(MediaLocationKind::Library));

        assert!(!expand_ancestors(&mut roots, &missing));
        assert!(!roots[0].is_expanded);
        assert!(!roots[0].children[0].is_expanded);
    }

    #[test]
    fn enumerate_visits_parents_before_children_depth_first() {
        let roots = vec![
            with_children(
                library("a", "a"),
                vec![
                    with_children(library("b", "a\\b"), vec![library("c", "a\\b\\c")]),
                    library("d", "a\\d"),
                ],
            ),
            library("e", "e"),
        ];

        let visited = enumerate(&roots)
            .into_iter()
            .map(|node| node.label.as_str())
            .collect::<Vec<_>>();

        assert_eq!(visited, vec!["a", "b", "c", "d", "e"]);
        assert!(enumerate(&[]).is_empty());
    }

    #[test]
    fn error_message_is_descriptive() {
        assert_eq!(
            FolderTreeError::EmptyFolderName.to_string(),
            "文件夹名称不能为空。"
        );
    }
}
