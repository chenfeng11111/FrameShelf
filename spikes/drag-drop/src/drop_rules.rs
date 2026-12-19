//! Port of the legacy `BrowseDropRules` + `MediaFormats` filter semantics.
//!
//! Legacy sources:
//! - `legacy/wpf/src/FrameShelf.App/ViewModels/BrowseDropRules.cs`
//! - `legacy/wpf/src/FrameShelf.App/Models/MediaFormats.cs`

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Image extensions supported by `MediaFormats.ImageExtensions` (without the leading dot,
/// compared case-insensitively).
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "tif", "tiff", "avif", "heic", "heif",
];

/// Video extensions supported by `MediaFormats.VideoExtensions`.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "avi", "mov", "wmv", "flv", "webm", "mpg", "mpeg", "ts", "m2ts", "3gp",
    "ogv",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

/// `MediaFormats.GetKind(path)`: extension-only, case-insensitive, `None` for unsupported files.
pub fn media_kind(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?;
    if IMAGE_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
        return Some(MediaKind::Image);
    }
    if VIDEO_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
        return Some(MediaKind::Video);
    }
    None
}

/// `BrowseDropRules.IsImportable(path)`: any existing directory is accepted (recursive import
/// happens later); a file is accepted only when its extension is a supported image or video.
/// Missing paths and I/O errors are rejected, never propagated.
pub fn is_importable(path: &Path) -> bool {
    path.is_dir() || (path.is_file() && media_kind(path).is_some())
}

/// `BrowseDropRules.AcceptedPaths(droppedPaths)`:
/// 1. trim surrounding whitespace from each dropped path, drop empty strings;
/// 2. de-duplicate case-insensitively keeping the first occurrence (even if that first
///    occurrence turns out not to be importable, matching the legacy `seen.Add(path)` order);
/// 3. keep existing directories and existing files with a supported media extension;
/// 4. preserve the original (trimmed) order.
///
/// Legacy takes `string[]` from WPF's `FileDrop`. Rust's dropped paths are `PathBuf`; we use
/// `to_string_lossy()` (Windows paths are UTF-16 and may contain unpaired surrogates) and
/// `to_lowercase()` for the case-insensitive set (an approximation of `OrdinalIgnoreCase`).
pub fn accepted_paths(dropped: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut accepted: Vec<PathBuf> = Vec::new();

    for dropped_path in dropped {
        let raw = dropped_path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !seen.insert(trimmed.to_lowercase()) {
            continue;
        }
        let path = PathBuf::from(trimmed);
        if is_importable(&path) {
            accepted.push(path);
        }
    }

    accepted
}

/// Paths that were carried by the drag but refused by [`accepted_paths`] (includes duplicates of
/// an accepted path, empty entries, missing paths and unsupported files). Used for status text
/// and to report rejected hover/drop feedback.
pub fn rejected_paths(dropped: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut rejected: Vec<PathBuf> = Vec::new();

    for dropped_path in dropped {
        let raw = dropped_path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            rejected.push(dropped_path.clone());
            continue;
        }
        if !seen.insert(trimmed.to_lowercase()) {
            rejected.push(PathBuf::from(trimmed));
            continue;
        }
        let path = PathBuf::from(trimmed);
        if !is_importable(&path) {
            rejected.push(path);
        }
    }

    rejected
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "frameshelf-drag-drop-rules-{tag}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn media_kind_matches_legacy_extension_tables() {
        assert_eq!(media_kind(Path::new("a.JPG")), Some(MediaKind::Image));
        assert_eq!(media_kind(Path::new("a.jpeg")), Some(MediaKind::Image));
        assert_eq!(media_kind(Path::new("a.webp")), Some(MediaKind::Image));
        assert_eq!(media_kind(Path::new("a.MP4")), Some(MediaKind::Video));
        assert_eq!(media_kind(Path::new("a.m2ts")), Some(MediaKind::Video));
        assert_eq!(media_kind(Path::new("a.txt")), None);
        assert_eq!(media_kind(Path::new("noext")), None);
        assert_eq!(media_kind(Path::new(".jpg")), None);
    }

    #[test]
    fn accepts_directories_and_media_files_only() {
        let dir = temp_dir("accept");
        let photo = dir.join("photo.JPG");
        let clip = dir.join("clip.mkv");
        let note = dir.join("notes.txt");
        let missing = dir.join("missing.png");
        let sub = dir.join("album");
        fs::write(&photo, b"x").unwrap();
        fs::write(&clip, b"x").unwrap();
        fs::write(&note, b"x").unwrap();
        fs::create_dir_all(&sub).unwrap();

        let dropped = vec![
            note.clone(),
            photo.clone(),
            missing.clone(),
            sub.clone(),
            clip.clone(),
        ];
        let accepted = accepted_paths(&dropped);
        assert_eq!(accepted, vec![photo.clone(), sub.clone(), clip.clone()]);
        let rejected = rejected_paths(&dropped);
        assert_eq!(rejected, vec![note, missing]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trims_empty_dedupes_case_insensitively_and_keeps_first_order() {
        let dir = temp_dir("dedupe");
        let photo = dir.join("Pic.PNG");
        fs::write(&photo, b"x").unwrap();

        let dropped = vec![
            PathBuf::from("   "),
            PathBuf::from(format!("  {}  ", photo.display())),
            PathBuf::from(photo.to_string_lossy().to_lowercase()),
            PathBuf::from(photo.to_string_lossy().to_uppercase()),
        ];
        let accepted = accepted_paths(&dropped);
        assert_eq!(accepted, vec![photo.clone()]);
        let rejected = rejected_paths(&dropped);
        assert_eq!(rejected.len(), 3, "blank + two duplicate spellings");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_occurrence_of_a_rejected_path_blocks_later_duplicates() {
        let dir = temp_dir("first-wins");
        let missing = dir.join("missing.png");
        let dropped = vec![
            missing.clone(),
            PathBuf::from(missing.to_string_lossy().to_uppercase()),
        ];
        assert!(accepted_paths(&dropped).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
