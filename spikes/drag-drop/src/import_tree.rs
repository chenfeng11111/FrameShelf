//! Turns accepted dropped paths into the flat, indented list shown in the import window.
//!
//! Legacy semantics (ImportService / FolderScanner):
//! - a dropped file becomes a single entry (the file itself);
//! - a dropped folder is scanned recursively and keeps its sub-directory structure: the folder
//!   itself is the root node and media files below it are listed under their relative paths.

use std::fs;
use std::path::{Path, PathBuf};

use crate::drop_rules::media_kind;

/// Safety caps for the spike demo so a pathological drop cannot freeze the UI thread.
pub const MAX_ENTRIES: usize = 2000;
pub const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder,
    Image,
    Video,
}

impl EntryKind {
    pub fn label(self) -> &'static str {
        match self {
            EntryKind::Folder => "文件夹",
            EntryKind::Image => "图片",
            EntryKind::Video => "视频",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportEntry {
    /// Path relative to the dropped root. For a dropped file this is just its file name; for a
    /// dropped folder it starts with the folder name and keeps every sub-directory component.
    pub relative: PathBuf,
    pub name: String,
    /// 0 for each accepted root, +1 per directory level below it.
    pub depth: usize,
    pub kind: EntryKind,
    /// Absolute source path on disk.
    pub source: PathBuf,
}

impl ImportEntry {
    /// Indented label for the import window list, e.g. `  clip.mp4`.
    pub fn display_line(&self) -> String {
        let indent = "  ".repeat(self.depth);
        let prefix = match self.kind {
            EntryKind::Folder => "▸ ",
            EntryKind::Image | EntryKind::Video => "· ",
        };
        format!("{indent}{prefix}{}", self.name)
    }

    /// Relative path rendered with backslashes (Windows) for display/logging.
    pub fn relative_display(&self) -> String {
        self.relative.to_string_lossy().replace('/', "\\")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportScan {
    pub entries: Vec<ImportEntry>,
    pub notes: Vec<String>,
    pub truncated: bool,
}

/// Walks the accepted roots in order. Directory children are sorted: sub-directories first, then
/// media files, each group case-insensitively by name. Non-media files inside folders are skipped
/// (the legacy `FolderScanner` only yields supported media). Directory symlinks / junctions are
/// not followed (`DirEntry::file_type` reports symlinks) to avoid cycles.
pub fn scan_import(roots: &[PathBuf]) -> ImportScan {
    let mut scan = ImportScan::default();
    for root in roots {
        if scan.entries.len() >= MAX_ENTRIES {
            scan.truncated = true;
            scan.notes
                .push(format!("达到条目上限 {MAX_ENTRIES}，其余内容已截断"));
            break;
        }
        if root.is_dir() {
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.to_string_lossy().into_owned());
            let relative = PathBuf::from(&name);
            scan.entries.push(ImportEntry {
                relative: relative.clone(),
                name,
                depth: 0,
                kind: EntryKind::Folder,
                source: root.clone(),
            });
            walk_dir(root, &relative, 1, &mut scan);
        } else if let Some(kind) = media_kind(root) {
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.to_string_lossy().into_owned());
            let entry_kind = match kind {
                crate::drop_rules::MediaKind::Image => EntryKind::Image,
                crate::drop_rules::MediaKind::Video => EntryKind::Video,
            };
            scan.entries.push(ImportEntry {
                relative: PathBuf::from(&name),
                name,
                depth: 0,
                kind: entry_kind,
                source: root.clone(),
            });
        } else {
            scan.notes.push(format!(
                "跳过（不是支持的媒体文件或文件夹）: {}",
                root.display()
            ));
        }
    }
    scan
}

fn walk_dir(dir: &Path, relative: &Path, depth: usize, scan: &mut ImportScan) {
    if depth > MAX_DEPTH {
        scan.notes
            .push(format!("达到目录深度上限 {MAX_DEPTH}: {}", dir.display()));
        return;
    }
    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) => {
            scan.notes
                .push(format!("无法读取目录 {}: {err}", dir.display()));
            return;
        }
    };

    let mut children: Vec<(PathBuf, String, bool)> = Vec::new();
    for entry in read_dir {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                scan.notes
                    .push(format!("无法读取目录项（{}）: {err}", dir.display()));
                continue;
            }
        };
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(err) => {
                scan.notes.push(format!(
                    "无法读取文件类型 {}: {err}",
                    entry.path().display()
                ));
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if file_type.is_symlink() {
            // Do not follow junctions/symlinks: prevents cycles and escaping the dropped tree.
            continue;
        }
        if file_type.is_dir() {
            children.push((path, name, true));
        } else if file_type.is_file() && media_kind(&path).is_some() {
            children.push((path, name, false));
        }
    }

    children.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
            .then_with(|| a.1.cmp(&b.1))
    });

    for (path, name, is_dir) in children {
        if scan.entries.len() >= MAX_ENTRIES {
            scan.truncated = true;
            if !scan.notes.iter().any(|n| n.contains("条目上限")) {
                scan.notes
                    .push(format!("达到条目上限 {MAX_ENTRIES}，其余内容已截断"));
            }
            return;
        }
        let child_relative = relative.join(&name);
        if is_dir {
            scan.entries.push(ImportEntry {
                relative: child_relative.clone(),
                name,
                depth,
                kind: EntryKind::Folder,
                source: path.clone(),
            });
            walk_dir(&path, &child_relative, depth + 1, scan);
        } else {
            let kind = match media_kind(&path) {
                Some(crate::drop_rules::MediaKind::Image) => EntryKind::Image,
                Some(crate::drop_rules::MediaKind::Video) => EntryKind::Video,
                None => continue,
            };
            scan.entries.push(ImportEntry {
                relative: child_relative,
                name,
                depth,
                kind,
                source: path,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_is_one_entry_and_folder_keeps_subdirectories() {
        let root =
            std::env::temp_dir().join(format!("frameshelf-drag-drop-tree-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let album = root.join("album");
        let sub = album.join("sub");
        let deep = sub.join("deep");
        let empty = album.join("empty-sub");
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(&empty).unwrap();
        fs::write(root.join("still.png"), b"x").unwrap();
        fs::write(album.join("cover.jpg"), b"x").unwrap();
        fs::write(album.join("readme.txt"), b"x").unwrap();
        fs::write(album.join("UPPER.JPG"), b"x").unwrap();
        fs::write(sub.join("clip.mp4"), b"x").unwrap();
        fs::write(deep.join("extra.webp"), b"x").unwrap();

        let scan = scan_import(&[root.join("still.png"), album.clone()]);
        let rels: Vec<String> = scan.entries.iter().map(|e| e.relative_display()).collect();
        assert_eq!(
            rels,
            vec![
                "still.png",
                "album",
                "album\\empty-sub",
                "album\\sub",
                "album\\sub\\deep",
                "album\\sub\\deep\\extra.webp",
                "album\\sub\\clip.mp4",
                "album\\cover.jpg",
                "album\\UPPER.JPG",
            ]
        );
        let cover = scan.entries.iter().find(|e| e.name == "cover.jpg").unwrap();
        assert_eq!(cover.depth, 1);
        assert_eq!(cover.kind, EntryKind::Image);
        let deep_file = scan
            .entries
            .iter()
            .find(|e| e.name == "extra.webp")
            .unwrap();
        assert_eq!(deep_file.depth, 3);

        let _ = fs::remove_dir_all(&root);
    }
}
