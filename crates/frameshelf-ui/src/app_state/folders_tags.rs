//! Folder tree state/actions and tag manager actions.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use frameshelf_core::models::{
    FolderEntry, FolderOrderState, FolderSortMode, MediaLocationKind, Tag, TagGroup,
};
use frameshelf_core::rules::duplicate_scan::DuplicateToleranceOption;
use frameshelf_core::rules::folder_tree::{
    self, FolderNode, is_top_level_library_folder, order_top_level, pin_first, remove_from_order,
    rename_in_order, sort_children,
};
use frameshelf_core::rules::natural_sort::NameComparer;
use frameshelf_core::rules::tag_group;

use super::{AppState, FolderKey, UiMessage};
use crate::services::LibraryServices;

pub fn node_key(node: &FolderNode) -> FolderKey {
    FolderKey::from_node(node)
}

pub fn collect_expanded(roots: &[FolderNode], expanded: &HashSet<FolderKey>) -> HashSet<FolderKey> {
    let mut out = HashSet::new();
    for node in roots {
        let key = node_key(node);
        if expanded.contains(&key) {
            out.insert(key);
        }
        out.extend(collect_expanded(&node.children, expanded));
    }
    out
}

pub fn find_node<'a>(roots: &'a [FolderNode], key: &FolderKey) -> Option<&'a FolderNode> {
    for node in roots {
        if &node_key(node) == key {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, key) {
            return Some(found);
        }
    }
    None
}

pub fn node_exists(roots: &[FolderNode], key: &FolderKey) -> bool {
    find_node(roots, key).is_some()
}

pub fn direct_count(
    roots: &[FolderNode],
    counts: &HashMap<FolderKey, i32>,
    key: &FolderKey,
) -> i32 {
    find_node(roots, key)
        .map(|node| count_direct(node, counts))
        .unwrap_or(0)
}

pub fn count_direct(node: &FolderNode, counts: &HashMap<FolderKey, i32>) -> i32 {
    *counts.get(&node_key(node)).unwrap_or(&0)
}

pub fn count_recursive(node: &FolderNode, counts: &HashMap<FolderKey, i32>) -> i32 {
    count_direct(node, counts)
        + node
            .children
            .iter()
            .map(|child| count_recursive(child, counts))
            .sum::<i32>()
}

/// Build the folder tree from disk folders, stored counts and stored order.
pub fn build_tree(
    disk_folders: &[String],
    entries: &[FolderEntry],
    order: &FolderOrderState,
    comparer: &dyn NameComparer,
    expanded: &HashSet<FolderKey>,
    selected: &FolderKey,
) -> (Vec<FolderNode>, HashMap<FolderKey, i32>) {
    let mut counts = HashMap::new();
    let mut library_counts: HashMap<String, i32> = HashMap::new();
    let mut referenced_counts: HashMap<String, i32> = HashMap::new();

    for entry in entries {
        match entry.location_kind {
            MediaLocationKind::Library => {
                if !entry.folder.is_empty() {
                    *library_counts.entry(entry.folder.clone()).or_insert(0) += entry.count;
                }
            }
            MediaLocationKind::Referenced => {
                *referenced_counts.entry(entry.folder.clone()).or_insert(0) += entry.count;
            }
        }
    }

    let mut all_folders: HashSet<String> = disk_folders.iter().cloned().collect();
    for folder in library_counts.keys() {
        let mut current = folder.clone();
        loop {
            all_folders.insert(current.clone());
            match current.rsplit_once(['\\', '/']) {
                Some((parent, _)) if !parent.is_empty() => current = parent.to_string(),
                _ => break,
            }
        }
    }

    // Build a hierarchy keyed by cumulative relative path.
    let mut nodes: HashMap<String, FolderNode> = HashMap::new();
    let mut top_level: Vec<String> = Vec::new();
    let mut sorted_folders: Vec<String> = all_folders.into_iter().collect();
    sorted_folders.sort();
    for folder in sorted_folders {
        let folder = folder.trim_matches(['\\', '/']).to_string();
        if folder.is_empty() {
            continue;
        }
        let parts: Vec<&str> = folder
            .split(['\\', '/'])
            .filter(|p| !p.is_empty())
            .collect();
        let mut prefix = String::new();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                prefix.push('\\');
            }
            prefix.push_str(part);
            if !nodes.contains_key(&prefix) {
                nodes.insert(
                    prefix.clone(),
                    FolderNode::new(*part, Some(&prefix), Some(MediaLocationKind::Library)),
                );
                if index == 0 {
                    top_level.push(prefix.clone());
                }
            }
        }
    }
    // Attach children deepest-first.
    let mut keys: Vec<String> = nodes.keys().cloned().collect();
    keys.sort_by_key(|folder| std::cmp::Reverse(folder.matches('\\').count()));
    for folder in keys {
        if let Some((parent, _)) = folder.rsplit_once('\\') {
            let child = nodes.get(&folder).cloned();
            if let (Some(parent_node), Some(child)) = (nodes.get_mut(parent), child) {
                parent_node.children.push(child);
            }
        }
    }
    let mut library_top: Vec<FolderNode> = top_level
        .iter()
        .filter_map(|folder| nodes.remove(folder))
        .collect();
    for node in &mut library_top {
        decorate_library_node(node, comparer);
    }
    let library_top = order_top_level(&library_top, order.mode, &order.folders, comparer);

    let referenced_node = build_referenced_tree(&referenced_counts, comparer);

    let all_root = FolderNode::new("全部媒体", None, None);
    let referenced_root = FolderNode::new("外部引用", None, Some(MediaLocationKind::Referenced));

    // Counts: library folder direct counts; aggregate roots are derived in views.
    for (folder, count) in &library_counts {
        counts.insert(FolderKey::library(folder.clone()), *count);
    }
    for (folder, count) in &referenced_counts {
        counts.insert(FolderKey::referenced(folder.clone()), *count);
    }
    counts.insert(FolderKey::all_media(), library_counts.values().sum::<i32>());
    counts.insert(
        FolderKey::referenced_root(),
        referenced_counts.values().sum::<i32>(),
    );

    let has_folders = matching_any(&library_top, selected);
    let _ = has_folders;

    let mut all_root = all_root;
    all_root.children = library_top;
    let mut referenced_root = referenced_root;
    referenced_root.children = referenced_node;

    let roots = vec![all_root, referenced_root];
    // Selected path ancestors are expanded.
    if !selected.is_all() && !selected.is_referenced_root() {
        let mut target = FolderNode::new(
            selected.folder_label(),
            selected.folder.as_deref(),
            selected.location_kind,
        );
        target.is_expanded = true;
        let _ = folder_tree::expand_ancestors(&mut roots.clone(), &target);
    }
    // propagate expanded flags into nodes for rule helpers
    let mut roots = roots;
    mark_expanded(&mut roots, expanded);
    let _ = selected;
    (roots, counts)
}

fn matching_any(nodes: &[FolderNode], _selected: &FolderKey) -> bool {
    !nodes.is_empty()
}

fn decorate_library_node(node: &mut FolderNode, comparer: &dyn NameComparer) {
    for child in &mut node.children {
        decorate_library_node(child, comparer);
    }
    sort_children(node, comparer);
}

fn build_referenced_tree(
    counts: &HashMap<String, i32>,
    comparer: &dyn NameComparer,
) -> Vec<FolderNode> {
    let mut top: Vec<FolderNode> = Vec::new();
    let mut folders: Vec<String> = counts.keys().cloned().collect();
    folders.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    for folder in folders {
        insert_referenced_path(&mut top, &folder);
    }
    fn sort_rec(nodes: &mut [FolderNode], comparer: &dyn NameComparer) {
        for node in nodes.iter_mut() {
            sort_rec(&mut node.children, comparer);
        }
        nodes.sort_by(|a, b| comparer.compare(&a.label, &b.label));
    }
    sort_rec(&mut top, comparer);
    top
}

fn insert_referenced_path(top: &mut Vec<FolderNode>, folder: &str) {
    let path = std::path::Path::new(folder);
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut prefix = std::path::PathBuf::new();
    for component in path.components() {
        let text = component.as_os_str().to_string_lossy().into_owned();
        prefix.push(component.as_os_str());
        let prefix_text = prefix.to_string_lossy().into_owned();
        let label = if text.is_empty() {
            prefix_text.clone()
        } else {
            text
        };
        parts.push((label, prefix_text));
    }
    insert_referenced_node(top, &parts, 0);
}

fn insert_referenced_node(nodes: &mut Vec<FolderNode>, parts: &[(String, String)], index: usize) {
    let Some((label, prefix)) = parts.get(index) else {
        return;
    };
    if let Some(pos) = nodes
        .iter()
        .position(|node| node.folder.as_deref() == Some(prefix.as_str()))
    {
        insert_referenced_node(&mut nodes[pos].children, parts, index + 1);
    } else {
        let mut node = FolderNode::new(
            label.clone(),
            Some(prefix.as_str()),
            Some(MediaLocationKind::Referenced),
        );
        insert_referenced_node(&mut node.children, parts, index + 1);
        nodes.push(node);
    }
}

fn mark_expanded(nodes: &mut [FolderNode], expanded: &HashSet<FolderKey>) {
    for node in nodes {
        node.is_expanded = expanded.contains(&node_key(node));
        mark_expanded(&mut node.children, expanded);
    }
}

fn collapse_other_expanded(roots: &mut [FolderNode], expanded: &HashSet<FolderKey>) {
    mark_expanded(roots, expanded);
}

fn tag_compare(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

impl AppState {
    pub fn folder_key_label(key: &FolderKey) -> String {
        key.folder_label()
    }

    pub fn find_folder_node(&self, key: &FolderKey) -> Option<&FolderNode> {
        find_node(&self.folder_tree.roots, key)
    }

    pub fn folder_direct_count(&self, node: &FolderNode) -> i32 {
        count_direct(node, &self.folder_tree.counts)
    }

    pub fn folder_recursive_count(&self, node: &FolderNode) -> i32 {
        count_recursive(node, &self.folder_tree.counts)
    }

    /// Select a folder node (browse filter follows automatically).
    pub fn select_folder(&mut self, key: FolderKey) {
        if self.folder_tree.selected == key {
            return;
        }
        self.folder_tree.selected = key.clone();
        self.expand_path_to(&key);
        self.browse.selection.clear();
        self.browse.selection_revision = self.browse.selection_revision.wrapping_add(1);
        self.browse.pending_scroll_to_top = true;
        self.reload_browse_async(true);
        self.apply_metadata_indexing_scope();
    }

    pub fn toggle_folder_expanded(&mut self, key: FolderKey) {
        if !self.folder_tree.expanded.remove(&key) {
            self.folder_tree.expanded.insert(key);
        }
        collapse_other_expanded(&mut self.folder_tree.roots, &self.folder_tree.expanded);
    }

    pub fn expand_path_to(&mut self, key: &FolderKey) {
        if key.is_all() || key.is_referenced_root() {
            return;
        }
        let Some(target) = self.find_folder_node(key).cloned() else {
            return;
        };
        let mut temp = self.folder_tree.roots.clone();
        let _ = folder_tree::expand_ancestors(&mut temp, &target);
        for node in folder_tree::enumerate(&temp) {
            if node.is_expanded {
                self.folder_tree.expanded.insert(node_key(node));
            }
        }
        collapse_other_expanded(&mut self.folder_tree.roots, &self.folder_tree.expanded);
    }

    pub fn set_folder_sort_mode(&mut self, mode: FolderSortMode) {
        if self.folder_tree.sort_mode == mode {
            return;
        }
        self.folder_tree.sort_mode = mode;
        self.reorder_folder_roots();
        self.save_folder_order_async();
    }

    pub fn pin_folder_to_top(&mut self, key: &FolderKey) {
        let Some(folder) = key
            .folder
            .as_deref()
            .filter(|_folder| key.location_kind == Some(MediaLocationKind::Library))
        else {
            return;
        };
        let node = self.find_folder_node(key).cloned();
        let Some(node) = node else { return };
        if !is_top_level_library_folder(&node) {
            return;
        }
        match pin_first(&self.folder_tree.manual_order, folder) {
            Ok(order) => {
                self.folder_tree.manual_order = order;
                self.folder_tree.sort_mode = FolderSortMode::Manual;
                self.reorder_folder_roots();
                self.save_folder_order_async();
            }
            Err(error) => self.show_error("无法置顶", error.to_string()),
        }
    }

    pub fn reorder_folder_roots(&mut self) {
        let comparer = self
            .services()
            .map(|services| services.name_comparer.clone())
            .unwrap_or_else(|| self.app_services.name_comparer.clone());
        if let Some(all) = self.folder_tree.roots.first_mut() {
            let ordered = order_top_level(
                &all.children,
                self.folder_tree.sort_mode,
                &self.folder_tree.manual_order,
                comparer.as_ref(),
            );
            all.children = ordered;
        }
        // Referenced tree and nested children always name-sorted.
        if let Some(referenced) = self.folder_tree.roots.get_mut(1) {
            sort_all_nested(&mut referenced.children, comparer.as_ref());
        }
    }

    pub(crate) fn save_folder_order_async(&self) {
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let state = FolderOrderState {
            mode: self.folder_tree.sort_mode,
            folders: self.folder_tree.manual_order.clone(),
        };
        let tx = self.make_poster();
        self.spawn_task("frameshelf-save-folder-order", move || {
            if let Err(error) = backend.save_folder_order(&state) {
                let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                    s.set_status(format!("保存文件夹顺序失败：{error}"));
                })));
            }
        });
    }

    /// Rename a top-level folder while keeping its manual order position.
    pub fn apply_folder_rename_in_order(&mut self, old_folder: &str, new_folder: &str) {
        if let Ok(order) = rename_in_order(&self.folder_tree.manual_order, old_folder, new_folder) {
            self.folder_tree.manual_order = order;
        }
        if self.folder_tree.selected.folder.as_deref() == Some(old_folder) {
            self.folder_tree.selected = FolderKey::library(new_folder.to_string());
        }
    }

    pub fn apply_folder_removed_from_order(&mut self, folder: &str) {
        if let Ok(order) = remove_from_order(&self.folder_tree.manual_order, folder) {
            self.folder_tree.manual_order = order;
        }
    }

    // ── Tags ────────────────────────────────────────────────────────────────

    pub fn tag_sections(&self) -> Vec<tag_group::TagGroupSection> {
        tag_group::build(
            &self.catalog.tags,
            Some(&self.catalog.groups),
            Some(&self.catalog.collapsed_sections),
            &|a, b| tag_compare(a, b),
            &|a, b| tag_compare(a, b),
        )
    }

    pub fn tag_group_options(&self) -> Vec<tag_group::TagGroupOption> {
        tag_group::build_options(
            Some(&self.catalog.groups),
            &|a, b| tag_compare(a, b),
            &|a, b| tag_compare(a, b),
        )
    }

    pub fn tag_move_targets(&self, tag: &Tag) -> Vec<tag_group::TagMoveTarget> {
        tag_group::build_move_targets(
            tag,
            Some(&self.catalog.groups),
            &|a, b| tag_compare(a, b),
            &|a, b| tag_compare(a, b),
        )
    }

    pub fn toggle_tag_section(&mut self, key: i64) {
        if !self.catalog.collapsed_sections.remove(&key) {
            self.catalog.collapsed_sections.insert(key);
        }
    }

    /// Run a backend mutation on the task pool, then refresh tags/browse.
    fn mutate_backend<F>(&mut self, name: &'static str, work: F)
    where
        F: FnOnce(&dyn frameshelf_core::traits::LibraryBackend) -> Result<(), String>
            + Send
            + 'static,
    {
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let tx = self.make_poster();
        let status_ok = name.to_string();
        self.spawn_task("frameshelf-tag-edit", move || {
            let result = work(backend.as_ref());
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => {
                        s.set_status(status_ok);
                        s.reload_browse_async(true);
                    }
                    Err(error) => s.show_error("标签操作失败", error),
                },
            )));
        });
    }

    pub fn create_tag_from_input(&mut self) {
        let name = self.catalog.new_tag_edit.text.trim().to_string();
        if name.is_empty() {
            self.catalog.error_text = Some("标签名称不能为空。".to_string());
            return;
        }
        self.catalog.error_text = None;
        let group_id = self.catalog.selected_target_group;
        self.catalog.new_tag_edit = rune::TextEdit::default();
        self.mutate_backend("已新建标签", move |backend| {
            backend
                .create_tag(&name, group_id)
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
    }

    pub fn rename_tag(&mut self, tag_id: i64, name: String) {
        self.mutate_backend("已重命名标签", move |backend| {
            backend.rename_tag(tag_id, &name).map_err(|e| e.to_string())
        });
    }

    pub fn delete_tag(&mut self, tag_id: i64) {
        self.mutate_backend("已删除标签", move |backend| {
            backend.delete_tag(tag_id).map_err(|e| e.to_string())
        });
    }

    pub fn create_tag_group(&mut self, name: String) {
        self.mutate_backend("已新建标签分组", move |backend| {
            backend
                .create_tag_group(&name)
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
    }

    pub fn rename_tag_group(&mut self, group_id: i64, name: String) {
        self.mutate_backend("已重命名标签分组", move |backend| {
            backend
                .rename_tag_group(group_id, &name)
                .map_err(|e| e.to_string())
        });
    }

    pub fn delete_tag_group(&mut self, group_id: i64) {
        self.mutate_backend("已删除标签分组", move |backend| {
            backend
                .delete_tag_group(group_id)
                .map_err(|e| e.to_string())
        });
    }

    pub fn move_tag_to_group(&mut self, tag_id: i64, group_id: Option<i64>) {
        self.mutate_backend("已移动标签", move |backend| {
            backend
                .set_tag_group(tag_id, group_id)
                .map_err(|e| e.to_string())
        });
    }

    pub fn apply_catalog(&mut self, tags: Vec<Tag>, groups: Vec<TagGroup>) {
        self.catalog.tags = tags;
        self.catalog.groups = groups;
        self.catalog.loaded = true;
        self.catalog.revision = self.catalog.revision.wrapping_add(1);
        let valid_groups: HashSet<i64> = self.catalog.groups.iter().map(|g| g.id).collect();
        self.catalog
            .collapsed_sections
            .retain(|key| *key == tag_group::UNGROUPED_KEY || valid_groups.contains(key));
        if let Some(selected) = self.catalog.selected_target_group
            && !valid_groups.contains(&selected)
        {
            self.catalog.selected_target_group = None;
        }
        let valid_tags: HashSet<i64> = self.catalog.tags.iter().map(|t| t.id).collect();
        self.browse
            .checked_tag_ids
            .retain(|id, _| valid_tags.contains(id));
        if let Some(picker) = self.dialog.as_mut().and_then(|d| match d {
            super::DialogState::TagPicker(state) => Some(state),
            _ => None,
        }) {
            picker.checked_new.retain(|id| valid_tags.contains(id));
        }
    }

    /// Build a standalone folder tree (MoveTo dialog / duplicate scope).
    pub fn build_library_root_tree(&self) -> FolderNode {
        let comparer = self
            .services()
            .map(|services| services.name_comparer.clone())
            .unwrap_or_else(|| self.app_services.name_comparer.clone());
        let children = self
            .folder_tree
            .roots
            .first()
            .map(|root| {
                let mut nodes = root.children.clone();
                sort_all_nested(&mut nodes, comparer.as_ref());
                nodes
            })
            .unwrap_or_default();
        let mut root = FolderNode::new("资源库根目录", Some(""), Some(MediaLocationKind::Library));
        root.children = children;
        root.is_expanded = true;
        root
    }

    pub fn tolerance_options() -> [DuplicateToleranceOption; 6] {
        frameshelf_core::rules::duplicate_scan::TOLERANCE_OPTIONS
    }
}

fn sort_all_nested(nodes: &mut [FolderNode], comparer: &dyn NameComparer) {
    for node in nodes.iter_mut() {
        sort_all_nested(&mut node.children, comparer);
        sort_children(node, comparer);
    }
    nodes.sort_by(|a, b| comparer.compare(&a.label, &b.label));
}

/// Used by the app to report folder operation failures consistently.
pub fn error_text(error: &impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn make_library_services_for_test(
    library: frameshelf_core::models::Library,
) -> Result<LibraryServices, String> {
    let store = frameshelf_core::services::library::open_store(&library)
        .map_err(|error| error.to_string())?;
    Ok(LibraryServices::minimal(library, store))
}
