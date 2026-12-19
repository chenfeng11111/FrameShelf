//! 标签分组规则（对应旧版 `ViewModels/TagGroupRules.cs`）。
//!
//! 构建标签管理器和「添加标签」弹窗中的分组标签列表。分组只是组织标签字典的一种方式：
//! 标签列在其所属分组之下，没有分组（或其分组已不存在）的标签列在「未分组」之下。
//!
//! 旧版用自然排序排列分组、用 `StringComparer.CurrentCultureIgnoreCase` 排列分区内的标签。
//! core 无法复刻区域文化排序，因此 [`build`]、[`build_options`] 与 [`build_move_targets`]
//! 都接收分组比较器与标签比较器两个参数。Windows 平台正式实现会传入 `StrCmpLogicalW` 与
//! 区域文化比较器；core 的调用方需显式提供。
//!
//! 输出为纯数据结构（分区、选项、移动目标），不包含命令或回调；命令绑定留给界面层。

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::models::{Tag, TagGroup};

/// 「未分组」分区使用的键，该分区没有数据库行。
pub const UNGROUPED_KEY: i64 = -1;

/// 「未分组」分区的显示名称。
pub const UNGROUPED_NAME: &str = "未分组";

/// 标签管理器中的一个分区：一个标签分组，或用于无分组标签的「未分组」分区。
///
/// 分区标题栏可以折叠；列表重建时界面层会保留该状态（由输入 `collapsed_group_keys`
/// 与输出的 `is_expanded` 表达）。
#[derive(Debug, Clone, PartialEq)]
pub struct TagGroupSection {
    /// 分组 id；「未分组」分区为 `None`。
    pub id: Option<i64>,
    /// 分区名称。
    pub name: String,
    /// 仅当资源库中完全没有分组时为 `false`：此时唯一的那个分区会作为普通列表显示，不带标题栏。
    pub show_header: bool,
    /// 分区是否展开；只有用户折叠过的分区才处于关闭状态。
    pub is_expanded: bool,
    /// 分区内的标签，已按传入的标签比较器排序。
    pub tags: Vec<Tag>,
}

impl TagGroupSection {
    /// 是否为「未分组」分区。
    pub fn is_ungrouped(&self) -> bool {
        self.id.is_none()
    }

    /// 「未分组」为 `false`，它不能重命名或删除。
    pub fn can_manage(&self) -> bool {
        self.id.is_some()
    }

    /// 用于记住折叠状态的标识；包含「未分组」分区。
    pub fn key(&self) -> i64 {
        self.id.unwrap_or(UNGROUPED_KEY)
    }
}

/// 标签分组选择框中的一个选项；`id` 为 `None` 表示「未分组」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagGroupOption {
    /// 分组 id；「未分组」为 `None`。
    pub id: Option<i64>,
    /// 显示名称。
    pub name: String,
}

/// 标签管理器中的一个「移到分组」目标；`group_id` 为 `None` 表示「未分组」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagMoveTarget {
    /// 目标分组名称。
    pub name: String,
    /// 目标分组 id；「未分组」为 `None`。
    pub group_id: Option<i64>,
}

/// 返回标签管理器的分组分区：按名称排序的每个分组（包括空分组），存在未分组标签时其后是
/// 「未分组」。当资源库中完全没有分组时，标签会作为一个无标题栏的单一分区显示，效果与平铺列表
/// 完全一致。
///
/// 分组使用 `compare_group_names` 排序；标签使用 `compare_tag_names` 排序后再分配到各分区，
/// 因此每个分区内的标签都保持该顺序。Windows 平台正式实现会传入 `StrCmpLogicalW` 与区域文化
/// 比较器；core 的调用方需显式提供。
///
/// 旧版在分组 id 重复时由 `ToDictionary` 抛出 `ArgumentException`；这里不抛异常，标签归入排序后
/// 第一个使用该 id 的分组，其余同 id 分组显示为空。
pub fn build(
    tags: &[Tag],
    groups: Option<&[TagGroup]>,
    collapsed_group_keys: Option<&HashSet<i64>>,
    compare_group_names: &dyn Fn(&str, &str) -> Ordering,
    compare_tag_names: &dyn Fn(&str, &str) -> Ordering,
) -> Vec<TagGroupSection> {
    let ordered_groups = order_groups(groups, compare_group_names);
    let mut ordered_tags: Vec<&Tag> = tags.iter().collect();
    ordered_tags.sort_by(|left, right| compare_tag_names(&left.name, &right.name));

    let mut buckets: Vec<Vec<Tag>> = vec![Vec::new(); ordered_groups.len()];
    let mut ungrouped = Vec::new();

    for tag in ordered_tags {
        if let Some(group_id) = tag.group_id
            && let Some(index) = ordered_groups.iter().position(|group| group.id == group_id)
        {
            buckets[index].push(tag.clone());
            continue;
        }

        ungrouped.push(tag.clone());
    }

    let show_header = !ordered_groups.is_empty();
    let is_expanded = |key: i64| collapsed_group_keys.is_none_or(|keys| !keys.contains(&key));
    let mut sections = Vec::with_capacity(ordered_groups.len() + 1);

    for (group, bucket) in ordered_groups.iter().zip(buckets) {
        sections.push(TagGroupSection {
            id: Some(group.id),
            name: group.name.clone(),
            show_header,
            is_expanded: is_expanded(group.id),
            tags: bucket,
        });
    }

    if !ungrouped.is_empty() {
        sections.push(TagGroupSection {
            id: None,
            name: UNGROUPED_NAME.to_owned(),
            show_header,
            is_expanded: is_expanded(UNGROUPED_KEY),
            tags: ungrouped,
        });
    }

    sections
}

/// 构建标签管理器「加到分组」选择框的选项：「未分组」在最前，其后是按名称排序的各分组。
///
/// Windows 平台正式实现会传入 `StrCmpLogicalW` 与区域文化比较器；core 的调用方需显式提供。
/// 本函数只列出分组，`compare_tag_names` 不参与排序，仅为与其他分组函数保持统一签名而保留。
pub fn build_options(
    groups: Option<&[TagGroup]>,
    compare_group_names: &dyn Fn(&str, &str) -> Ordering,
    _compare_tag_names: &dyn Fn(&str, &str) -> Ordering,
) -> Vec<TagGroupOption> {
    let ordered_groups = order_groups(groups, compare_group_names);
    let mut options = Vec::with_capacity(ordered_groups.len() + 1);

    options.push(TagGroupOption {
        id: None,
        name: UNGROUPED_NAME.to_owned(),
    });

    for group in ordered_groups {
        options.push(TagGroupOption {
            id: Some(group.id),
            name: group.name.clone(),
        });
    }

    options
}

/// 构建标签的「移到分组」目标：其他每个分组，以及标签当前位于某个分组时附加的「未分组」。
///
/// 旧版通过 `commandFactory` 为每个目标创建命令；core 只返回目标列表（名称 +
/// `Option<i64>` 分组 id），命令绑定留给界面层。
///
/// Windows 平台正式实现会传入 `StrCmpLogicalW` 与区域文化比较器；core 的调用方需显式提供。
/// 本函数只列出分组，`compare_tag_names` 不参与排序，仅为与其他分组函数保持统一签名而保留。
pub fn build_move_targets(
    tag: &Tag,
    groups: Option<&[TagGroup]>,
    compare_group_names: &dyn Fn(&str, &str) -> Ordering,
    _compare_tag_names: &dyn Fn(&str, &str) -> Ordering,
) -> Vec<TagMoveTarget> {
    let ordered_groups = order_groups(groups, compare_group_names);
    let current_group_id = tag
        .group_id
        .filter(|group_id| ordered_groups.iter().any(|group| group.id == *group_id));

    let mut targets = Vec::with_capacity(ordered_groups.len() + 1);

    for group in ordered_groups {
        if Some(group.id) == current_group_id {
            continue;
        }

        targets.push(TagMoveTarget {
            name: group.name.clone(),
            group_id: Some(group.id),
        });
    }

    if current_group_id.is_some() {
        targets.push(TagMoveTarget {
            name: UNGROUPED_NAME.to_owned(),
            group_id: None,
        });
    }

    targets
}

/// 分组始终按名称、以与文件夹相同的自然排序列出（由调用方提供的比较器决定）。
fn order_groups<'a>(
    groups: Option<&'a [TagGroup]>,
    compare_group_names: &dyn Fn(&str, &str) -> Ordering,
) -> Vec<&'a TagGroup> {
    let mut ordered: Vec<&TagGroup> = groups.unwrap_or(&[]).iter().collect();
    ordered.sort_by(|left, right| compare_group_names(&left.name, &right.name));
    ordered
}

#[cfg(test)]
mod tests {
    use super::{
        TagGroupOption, TagGroupSection, TagMoveTarget, UNGROUPED_KEY, UNGROUPED_NAME, build,
        build_move_targets, build_options,
    };
    use crate::models::{Tag, TagGroup};
    use std::cmp::Ordering;
    use std::collections::HashSet;

    fn scenes() -> TagGroup {
        TagGroup {
            id: 10,
            name: "Scenes".to_owned(),
        }
    }

    fn styles() -> TagGroup {
        TagGroup {
            id: 11,
            name: "Styles".to_owned(),
        }
    }

    fn tag(id: i64, name: &str, media_count: i32, group_id: Option<i64>) -> Tag {
        Tag {
            id,
            name: name.to_owned(),
            media_count,
            group_id,
        }
    }

    fn ignore_case(left: &str, right: &str) -> Ordering {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right))
    }

    fn tag_names(section: &TagGroupSection) -> Vec<&str> {
        section.tags.iter().map(|tag| tag.name.as_str()).collect()
    }

    #[test]
    fn tags_without_groups_form_one_plain_section() {
        let sections = build(
            &[tag(1, "beta", 1, None), tag(2, "Alpha", 1, None)],
            None,
            None,
            &ignore_case,
            &ignore_case,
        );

        let section = &sections[0];
        assert_eq!(sections.len(), 1);
        assert!(!section.show_header);
        assert!(section.is_ungrouped());
        assert_eq!(section.key(), UNGROUPED_KEY);
        assert_eq!(section.name, UNGROUPED_NAME);
        assert_eq!(tag_names(section), ["Alpha", "beta"]);
    }

    #[test]
    fn groups_are_listed_by_name_and_ungrouped_tags_come_last() {
        let sections = build(
            &[
                tag(1, "Forest", 1, Some(10)),
                tag(2, "Mono", 1, Some(11)),
                tag(3, "Misc", 1, None),
            ],
            Some(&[styles(), scenes()]),
            None,
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(
            sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["Scenes", "Styles", UNGROUPED_NAME]
        );
        assert!(sections.iter().all(|section| section.show_header));
        assert_eq!(tag_names(&sections[0]), ["Forest"]);
        assert_eq!(
            sections[1]
                .tags
                .iter()
                .map(|tag| tag.group_id)
                .collect::<Vec<_>>(),
            [Some(11)]
        );
        assert_eq!(tag_names(&sections[2]), ["Misc"]);
    }

    #[test]
    fn tags_are_sorted_by_name_inside_their_group() {
        let sections = build(
            &[
                tag(1, "zeta", 1, Some(10)),
                tag(2, "Alpha", 1, Some(10)),
                tag(3, "beta", 1, Some(10)),
            ],
            Some(&[scenes()]),
            None,
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(tag_names(&sections[0]), ["Alpha", "beta", "zeta"]);
    }

    #[test]
    fn empty_groups_are_shown_so_that_they_can_be_filled() {
        let sections = build(
            &[],
            Some(&[scenes(), styles()]),
            None,
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(
            sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["Scenes", "Styles"]
        );
        assert!(sections.iter().all(|section| section.tags.is_empty()));
        assert!(!sections.iter().any(TagGroupSection::is_ungrouped));
    }

    #[test]
    fn tags_of_a_missing_group_fall_back_to_ungrouped() {
        let sections = build(
            &[tag(1, "Forest", 1, Some(99))],
            Some(&[scenes()]),
            None,
            &ignore_case,
            &ignore_case,
        );

        let ungrouped = sections
            .iter()
            .find(|section| section.is_ungrouped())
            .expect("missing group tags should produce an ungrouped section");

        assert_eq!(tag_names(ungrouped), ["Forest"]);
    }

    #[test]
    fn previously_collapsed_sections_stay_collapsed() {
        let collapsed = HashSet::from([10]);
        let sections = build(
            &[tag(1, "Forest", 1, Some(10)), tag(2, "Misc", 1, None)],
            Some(&[scenes()]),
            Some(&collapsed),
            &ignore_case,
            &ignore_case,
        );

        assert!(!sections[0].is_expanded);
        assert!(sections[1].is_expanded);
    }

    #[test]
    fn target_group_options_put_ungrouped_first_and_follow_name_order() {
        let options = build_options(Some(&[styles(), scenes()]), &ignore_case, &ignore_case);

        assert_eq!(
            options
                .iter()
                .map(|option| option.name.as_str())
                .collect::<Vec<_>>(),
            [UNGROUPED_NAME, "Scenes", "Styles"]
        );
        assert_eq!(
            options,
            vec![
                TagGroupOption {
                    id: None,
                    name: UNGROUPED_NAME.to_owned(),
                },
                TagGroupOption {
                    id: Some(10),
                    name: "Scenes".to_owned(),
                },
                TagGroupOption {
                    id: Some(11),
                    name: "Styles".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn move_targets_offer_every_other_group_and_ungrouped_when_grouped() {
        let targets = build_move_targets(
            &tag(1, "Forest", 0, Some(10)),
            Some(&[styles(), scenes()]),
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(
            targets,
            vec![
                TagMoveTarget {
                    name: "Styles".to_owned(),
                    group_id: Some(11),
                },
                TagMoveTarget {
                    name: UNGROUPED_NAME.to_owned(),
                    group_id: None,
                },
            ]
        );
    }

    #[test]
    fn ungrouped_tags_can_only_be_moved_into_groups() {
        let targets = build_move_targets(
            &tag(1, "Misc", 0, None),
            Some(&[styles(), scenes()]),
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(
            targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["Scenes", "Styles"]
        );
        assert!(targets.iter().all(|target| target.group_id.is_some()));
    }

    #[test]
    fn tags_without_any_group_have_no_move_targets() {
        let targets =
            build_move_targets(&tag(1, "Misc", 0, None), None, &ignore_case, &ignore_case);

        assert!(targets.is_empty());
    }

    #[test]
    fn tags_of_a_missing_group_are_treated_as_ungrouped_when_moving() {
        let targets = build_move_targets(
            &tag(1, "Forest", 0, Some(99)),
            Some(&[scenes()]),
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(
            targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["Scenes"]
        );
    }

    #[test]
    fn collapsed_ungrouped_section_stays_collapsed() {
        let collapsed = HashSet::from([UNGROUPED_KEY]);
        let sections = build(
            &[tag(1, "Misc", 0, None)],
            None,
            Some(&collapsed),
            &ignore_case,
            &ignore_case,
        );

        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].key(), UNGROUPED_KEY);
        assert!(!sections[0].is_expanded);
    }

    #[test]
    fn empty_library_builds_no_sections() {
        assert!(build(&[], None, None, &ignore_case, &ignore_case).is_empty());
        assert!(build(&[], Some(&[]), None, &ignore_case, &ignore_case).is_empty());
    }

    #[test]
    fn caller_provided_comparators_control_the_order() {
        // 反向比较器：分组与标签都按传入比较器倒序。
        let reverse = |left: &str, right: &str| right.cmp(left);
        let sections = build(
            &[tag(1, "Alpha", 0, Some(10)), tag(2, "beta", 0, Some(10))],
            Some(&[styles(), scenes()]),
            None,
            &reverse,
            &reverse,
        );

        assert_eq!(
            sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["Styles", "Scenes"]
        );
        assert_eq!(tag_names(&sections[1]), ["beta", "Alpha"]);

        let options = build_options(Some(&[styles(), scenes()]), &reverse, &ignore_case);
        assert_eq!(
            options
                .iter()
                .map(|option| option.name.as_str())
                .collect::<Vec<_>>(),
            [UNGROUPED_NAME, "Styles", "Scenes"]
        );

        let targets = build_move_targets(
            &tag(3, "Forest", 0, Some(10)),
            Some(&[styles(), scenes()]),
            &reverse,
            &ignore_case,
        );
        assert_eq!(
            targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["Styles", UNGROUPED_NAME]
        );
    }

    #[test]
    fn sections_expose_management_helpers() {
        let sections = build(
            &[tag(1, "Misc", 0, None)],
            Some(&[scenes()]),
            None,
            &ignore_case,
            &ignore_case,
        );

        assert!(sections[0].can_manage());
        assert_eq!(sections[0].key(), 10);
        assert!(!sections[1].can_manage());
        assert_eq!(sections[1].key(), UNGROUPED_KEY);
    }
}
