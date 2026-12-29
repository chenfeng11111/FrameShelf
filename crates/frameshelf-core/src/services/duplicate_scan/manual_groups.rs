use std::collections::{HashMap, HashSet};

use crate::models::{DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind};
use crate::rules::duplicate_grouping::pick_suggested_keep;

/// 手动分组中表示「尚未选择保留项」的 `keep_id`。
const NO_KEEP_ID: i64 = 0;

/// 一个手动合并的分组。
///
/// 对应旧版 `DuplicateVideosDialogViewModel.ManualGroup`：按媒体 id 保存，以便在重新查重后
/// 仍然存在。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManualGroup {
    /// 组内成员的媒体 id，按加入顺序保存；应用时按提交去重并重新排序。
    pub media_ids: Vec<i64>,
    /// 要保留的副本 id；0 表示「尚未选择」，重建分组时会给出建议。
    pub keep_id: i64,
}

/// 用户手动合并的分组；在取消合并之前，它们优先于自动分组。
///
/// 这是纯数据结构，对应旧版 `DuplicateVideosDialogViewModel` 中与界面无关的手动分组规则：
/// 合并所选、设为保留、取消合并，以及把手动分组应用到自动分组结果上。调整容差或重新扫描后
/// 手动组仍保留，并按组内最短时长重新定位。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManualGroups {
    groups: Vec<ManualGroup>,
}

impl ManualGroups {
    /// 创建空的手动分组集合。
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否没有任何手动分组。
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// 手动分组的数量。
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    /// 只读访问当前手动分组。
    pub fn groups(&self) -> &[ManualGroup] {
        &self.groups
    }

    /// 返回包含给定媒体 id 的手动分组。
    pub fn group_for(&self, media_id: i64) -> Option<&ManualGroup> {
        self.groups
            .iter()
            .find(|group| group.media_ids.contains(&media_id))
    }

    /// 把选中的媒体合并成一个手动分组，不考虑它们的时长。
    ///
    /// 选中不足两项时不做任何事并返回 `false`。选中的 id 会从其他手动分组中移除；成员少于
    /// 两个的分组会随之消失。若选中的项原本全部属于同一个手动分组（例如对同一个分组再次合并
    /// 或选择其中的一部分），且该分组此前选定的保留项仍在这次选中的 id 中，则保留该选择；
    /// 否则保留项清为「尚未选择」，由重建分组时给出建议。成功合并返回 `true`。
    pub fn merge_selected(&mut self, selected_ids: &[i64]) -> bool {
        if selected_ids.len() < 2 {
            return false;
        }

        let mut ids = Vec::with_capacity(selected_ids.len());
        for &id in selected_ids {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }

        // 扩展现有的手动分组时，保留用户此前在该分组中已选定的副本。
        let existing_index = self
            .groups
            .iter()
            .position(|group| ids.iter().all(|id| group.media_ids.contains(id)));
        let previous_keep = existing_index.map(|index| self.groups[index].keep_id);

        let mut retained = Vec::with_capacity(self.groups.len());
        let mut target_index = None;

        for (index, mut group) in std::mem::take(&mut self.groups).into_iter().enumerate() {
            group.media_ids.retain(|id| !ids.contains(id));

            if group.media_ids.len() < 2 {
                continue;
            }

            if Some(index) == existing_index {
                target_index = Some(retained.len());
            }

            retained.push(group);
        }

        self.groups = retained;

        let target_index = match target_index {
            Some(index) => index,
            None => {
                self.groups.push(ManualGroup::default());
                self.groups.len() - 1
            }
        };

        let target = &mut self.groups[target_index];

        for &id in &ids {
            if !target.media_ids.contains(&id) {
                target.media_ids.push(id);
            }
        }

        // 0 表示「尚未选择」：重建分组时会建议组内文件最大的那个。
        target.keep_id = match previous_keep {
            Some(keep) if ids.contains(&keep) => keep,
            _ => NO_KEEP_ID,
        };

        true
    }

    /// 取消合并所有包含选中行的手动分组；有分组被移除时返回 `true`。
    pub fn unmerge(&mut self, selected_ids: &[i64]) -> bool {
        if selected_ids.is_empty() {
            return false;
        }

        let before = self.groups.len();
        self.groups
            .retain(|group| !group.media_ids.iter().any(|id| selected_ids.contains(id)));
        self.groups.len() != before
    }

    /// 把给定媒体设为其所属手动分组的保留项。
    ///
    /// 只有手动合并的分组允许这样做：自动分组使用文件最大的那个作为建议保留项。媒体不属于
    /// 任何手动分组时不做任何事并返回 `false`。
    pub fn set_keep(&mut self, media_id: i64) -> bool {
        let Some(group) = self
            .groups
            .iter_mut()
            .find(|group| group.media_ids.contains(&media_id))
        else {
            return false;
        };

        group.keep_id = media_id;
        true
    }

    /// 把手动分组应用到自动分组结果上，并返回合并后的分组列表。
    ///
    /// 手动分组按「组内最短时长」排进自动分组之间（即所选文件中最上面那一行的位置），并把
    /// 它们的成员从原属的自动分组中移除。已不属于本次查重的 id（文件夹变了）会被丢弃，成员
    /// 少于两个的分组会消失。手动分组的保留项是用户选择的那一个；尚未选择或已不在组内时为
    /// 文件最大的那个。自动分组被取走成员后会在剩余成员中重新挑选保留项；只剩一个成员的分组
    /// 记为 [`DuplicateGroupVisualKind::SinglePicture`] 且不再带保留项。
    ///
    /// 手动分组优先于自动分组的所有规则；本方法也会同步清理并更新 [`ManualGroups`] 中的状态。
    pub fn apply_to(
        &mut self,
        automatic_groups: &[DuplicateGroup],
        candidates: &[DuplicateCandidate],
    ) -> Vec<DuplicateGroup> {
        if self.groups.is_empty() {
            return automatic_groups.to_vec();
        }

        let candidates_by_id: HashMap<i64, &DuplicateCandidate> = candidates
            .iter()
            .map(|candidate| (candidate.record.id, candidate))
            .collect();

        for manual in &mut self.groups {
            manual
                .media_ids
                .retain(|id| candidates_by_id.contains_key(id));
        }

        self.groups.retain(|manual| manual.media_ids.len() >= 2);

        let mut claimed = HashSet::new();
        let mut manual_groups = Vec::new();

        for manual in &mut self.groups {
            let mut seen = HashSet::new();
            let mut items = Vec::new();

            for &id in &manual.media_ids {
                if !seen.insert(id) {
                    continue;
                }

                if let Some(candidate) = candidates_by_id.get(&id).copied() {
                    items.push(candidate.clone());
                }
            }

            items.sort_by(|left, right| {
                left.duration_ms.cmp(&right.duration_ms).then_with(|| {
                    compare_file_names(&left.record.file_name, &right.record.file_name)
                })
            });

            if items.len() < 2 {
                continue;
            }

            let keep_id = items
                .iter()
                .find(|item| item.record.id == manual.keep_id)
                .map(|item| item.record.id)
                .or_else(|| pick_suggested_keep(&items).map(|item| item.record.id));

            let Some(keep_id) = keep_id else {
                continue;
            };

            for item in &mut items {
                item.is_suggested_keep = item.record.id == keep_id;
            }

            manual.keep_id = keep_id;
            claimed.extend(items.iter().map(|item| item.record.id));

            manual_groups.push(DuplicateGroup {
                items,
                visual_kind: DuplicateGroupVisualKind::Manual,
            });
        }

        let mut automatic_leftovers = Vec::new();

        for group in automatic_groups {
            let mut remaining: Vec<DuplicateCandidate> = group
                .items
                .iter()
                .filter(|item| !claimed.contains(&item.record.id))
                .cloned()
                .collect();

            if remaining.is_empty() {
                continue;
            }

            if remaining.len() == group.items.len() {
                automatic_leftovers.push(group.clone());
                continue;
            }

            // 该分组有成员被手动分组取走：在剩余成员中重新挑选保留项。
            if remaining.len() == 1 {
                // 只剩一个成员时，组内已没有与它对应的副本，因此它不能作为保留项。
                remaining[0].is_suggested_keep = false;

                automatic_leftovers.push(DuplicateGroup {
                    items: remaining,
                    visual_kind: DuplicateGroupVisualKind::SinglePicture,
                });
                continue;
            }

            let keep_id = remaining
                .iter()
                .find(|item| item.is_suggested_keep)
                .map(|item| item.record.id)
                .or_else(|| pick_suggested_keep(&remaining).map(|item| item.record.id));

            if let Some(keep_id) = keep_id {
                for item in &mut remaining {
                    item.is_suggested_keep = item.record.id == keep_id;
                }
            }

            automatic_leftovers.push(DuplicateGroup {
                items: remaining,
                visual_kind: group.visual_kind,
            });
        }

        // 按组内最短时长排序，让手动组落在“所选文件中最上面那一行”的位置（结果列表本身按
        // 时长升序），而不是固定排到最前面。时长相同的组保持原顺序，手动组排在自动组之前。
        let mut groups: Vec<DuplicateGroup> = manual_groups
            .into_iter()
            .chain(automatic_leftovers)
            .collect();

        groups.sort_by(|left, right| {
            left.anchor_ms()
                .cmp(&right.anchor_ms())
                .then_with(|| manual_rank(left).cmp(&manual_rank(right)))
        });

        groups
    }
}

/// 手动分组排在同时长的自动分组之前。
fn manual_rank(group: &DuplicateGroup) -> u8 {
    if group.visual_kind == DuplicateGroupVisualKind::Manual {
        0
    } else {
        1
    }
}

/// 对应旧版 `StringComparer.OrdinalIgnoreCase`。与规则模块保持同一实现：按 Unicode 大写映射后
/// 的序数比较；对常用文件名（包括 ASCII）与 .NET 一致。
fn compare_file_names(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_lowercase().cmp(&right.to_lowercase())
}
