use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use crate::models::Library;
use crate::services::path_guard;

use super::paths::path_key;
use super::plan::Candidate;

/// 删除移动导入之后已变空的文件夹，先处理最深的层级。
///
/// 仍然存放其他文件的文件夹，以及资源库内的所有内容，都保持不动（对应旧版
/// `RemoveEmptySourceDirectories`）。
pub(super) fn remove_empty_source_directories(library: &Library, candidates: &[Candidate]) {
    let mut seen_roots: HashSet<String> = HashSet::new();
    let mut roots: Vec<String> = Vec::new();

    for candidate in candidates {
        if let Some(root) = &candidate.source_root
            && seen_roots.insert(path_key(root))
        {
            roots.push(root.clone());
        }
    }

    for root in roots {
        let root_path = Path::new(&root);

        if !root_path.is_dir()
            || path_guard::is_reparse_point(root_path)
            || library.contains_folder(&root)
        {
            continue;
        }

        let mut directories = match collect_directories_recursive(root_path) {
            Ok(directories) => directories,
            Err(_) => continue,
        };
        directories.push(root);

        directories.sort_by_key(|directory| Reverse(directory.len()));

        for directory in directories {
            if library.contains_folder(&directory) {
                continue;
            }

            let Ok(mut entries) = fs::read_dir(&directory) else {
                continue;
            };

            if entries.next().is_none() {
                // 该文件夹保留：它不为空或无法删除。
                let _ = fs::remove_dir(&directory);
            }
        }
    }
}

/// 递归收集目录下的全部子目录（不含 `root` 自身）。
///
/// 目录联接与符号链接目录不会被收集：清理空目录绝不能伸到它们指向的位置。
fn collect_directories_recursive(root: &Path) -> io::Result<Vec<String>> {
    let mut directories = Vec::new();
    let mut pending = vec![root.to_path_buf()];

    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            let is_directory = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());

            if is_directory && !path_guard::is_reparse_point(&path) {
                directories.push(path.to_string_lossy().into_owned());
                pending.push(path);
            }
        }
    }

    Ok(directories)
}
