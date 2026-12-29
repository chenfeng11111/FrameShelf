use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{ImportMode, ImportRequest, Library, MediaItem, MediaKind, MediaLocationKind};
use crate::rules::media_formats;
use crate::services::library::format_utc_time;
use crate::services::path_guard;
use crate::services::scanner;

use super::conflict::{find_free_target_path, is_same_file};
use super::paths::{is_inside_data_directory, join_root, normalize_full_path, path_key};

/// 枚举候选并保留每个候选的来源根目录（文件夹来源用于重建目录结构）。
pub(super) fn enumerate_candidates_core(
    source_paths: &[String],
    recursive: bool,
    cancel: &CancelToken,
) -> Result<Vec<Candidate>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut candidates: Vec<Candidate> = Vec::new();

    for source_path in source_paths {
        cancel.check()?;

        if source_path.trim().is_empty() {
            continue;
        }

        let full_path = normalize_full_path(source_path);
        let path = Path::new(&full_path);

        if path.is_dir() {
            let items = match scanner::scan_folder(&full_path, recursive, cancel) {
                Ok(items) => items,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(Error::NotFound(_)) | Err(Error::Invalid(_)) => continue,
                Err(error) => return Err(error),
            };

            cancel.check()?;

            for item in items {
                cancel.check()?;
                add_candidate(&mut candidates, &mut seen, item, Some(full_path.clone()));
            }
        } else if path.is_file()
            && let Some(kind) = media_formats::get_kind(&full_path)
        {
            let item = build_media_item(path, &full_path, kind)?;
            add_candidate(&mut candidates, &mut seen, item, None);
        }
    }

    return Ok(candidates);

    fn add_candidate(
        candidates: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
        item: MediaItem,
        source_root: Option<String>,
    ) {
        let item_path = Path::new(&item.file_path);

        if !item_path.is_file() || is_inside_data_directory(&item.file_path) {
            return;
        }

        let canonical_path = normalize_full_path(&item.file_path);

        if seen.insert(path_key(&canonical_path)) {
            candidates.push(Candidate { item, source_root });
        }
    }
}

/// 为单个文件构造 [`MediaItem`]（对应旧版 `MediaItem.FromFile`）。
fn build_media_item(path: &Path, full_path: &str, kind: MediaKind) -> Result<MediaItem> {
    let metadata = fs::metadata(path)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::Other(format!("无效的文件路径：{}", path.display())))?
        .to_string_lossy()
        .into_owned();
    let size_bytes = i64::try_from(metadata.len()).map_err(|_| {
        Error::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "文件大小超出范围。",
        ))
    })?;

    Ok(MediaItem {
        file_path: full_path.to_string(),
        file_name,
        kind,
        size_bytes,
        last_write_time: format_utc_time(metadata.modified()?),
    })
}

/// 生成导入计划（对应旧版 `BuildPlans`）。
pub(super) fn build_plans(
    library: &Library,
    request: &ImportRequest,
    candidates: &[Candidate],
    cancel: &CancelToken,
) -> Result<Vec<ImportPlan>> {
    let target_folder = normalize_target_folder(request.target_folder.as_deref())?;
    let mut claimed_targets: HashSet<String> = HashSet::new();
    let mut plans: Vec<ImportPlan> = Vec::with_capacity(candidates.len());

    for candidate in candidates {
        cancel.check()?;

        let item = &candidate.item;

        // 已经在资源库内（且真实路径也在库内）的源文件直接登记为库内文件，不复制也不移动。
        if path_guard::is_within_library(library, Path::new(&item.file_path)) {
            let Some(relative_path) = library.try_get_relative_path(&item.file_path) else {
                continue;
            };
            if !path_guard::is_safe_stored_path(&relative_path) {
                continue;
            }

            let full_path = join_root(library.root_path(), &relative_path);
            claimed_targets.insert(path_key(&full_path));

            plans.push(ImportPlan {
                item: item.clone(),
                location_kind: MediaLocationKind::Library,
                stored_path: relative_path,
                full_path,
                needs_transfer: false,
                source_left_in_place: false,
            });

            continue;
        }

        if request.mode == ImportMode::Reference {
            let full_path = normalize_full_path(&item.file_path);

            plans.push(ImportPlan {
                item: item.clone(),
                location_kind: MediaLocationKind::Referenced,
                stored_path: full_path.clone(),
                full_path,
                needs_transfer: false,
                source_left_in_place: false,
            });

            continue;
        }

        let relative_target = build_target_relative_path(candidate, &target_folder);
        let desired_path = join_root(library.root_path(), &relative_target);
        let target_is_file = Path::new(&desired_path).is_file();
        let (target_path, needs_transfer, source_left_in_place) =
            if target_is_file && is_same_file(Path::new(&desired_path), item) {
                // 相同的文件已在资源库中。移动模式下会保留原文件：
                // 源文件只会通过移动其本身来移除。
                (desired_path, false, request.mode == ImportMode::Move)
            } else if target_is_file || claimed_targets.contains(&path_key(&desired_path)) {
                (
                    find_free_target_path(&desired_path, &claimed_targets)?,
                    true,
                    false,
                )
            } else {
                (desired_path, true, false)
            };

        claimed_targets.insert(path_key(&target_path));

        let Some(stored_path) = library.try_get_relative_path(&target_path) else {
            return Err(Error::Invalid(format!(
                "目标路径不在资源库内：{target_path}"
            )));
        };
        if !path_guard::is_safe_stored_path(&stored_path)
            || !path_guard::is_within_library(library, Path::new(&target_path))
        {
            return Err(Error::Invalid(format!(
                "目标路径不在资源库内：{target_path}"
            )));
        }

        plans.push(ImportPlan {
            item: item.clone(),
            location_kind: MediaLocationKind::Library,
            stored_path,
            full_path: target_path,
            needs_transfer,
            source_left_in_place,
        });
    }

    Ok(plans)
}

/// 构造目标相对路径（对应旧版 `BuildTargetRelativePath`）。
fn build_target_relative_path(candidate: &Candidate, target_folder: &str) -> String {
    let mut path = PathBuf::new();

    if !target_folder.is_empty() {
        path.push(target_folder);
    }

    if let Some(source_root) = &candidate.source_root {
        let root = Path::new(source_root);
        let folder_name = root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        if !folder_name.is_empty() {
            path.push(folder_name);
        }

        let relative_path = Path::new(&candidate.item.file_path)
            .strip_prefix(root)
            .map(Path::to_path_buf)
            .unwrap_or_else(|_| PathBuf::from(&candidate.item.file_name));

        path.push(relative_path);
    } else {
        path.push(&candidate.item.file_name);
    }

    path.to_string_lossy().into_owned()
}

/// 规范化目标文件夹：空白视为资源库根目录；过滤空段、`.` 与 `..`（对应旧版
/// `NormalizeTargetFolder`）；任何一段名为 `.frameshelf`（不区分大小写）时拒绝。
fn normalize_target_folder(target_folder: Option<&str>) -> Result<String> {
    let Some(target_folder) = target_folder else {
        return Ok(String::new());
    };

    if target_folder.trim().is_empty() {
        return Ok(String::new());
    }

    let segments: Vec<&str> = target_folder
        .split(['\\', '/'])
        .filter(|segment| !segment.is_empty() && *segment != "." && *segment != "..")
        .collect();

    if segments
        .iter()
        .any(|segment| segment.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME))
    {
        return Err(Error::Invalid(
            "目标文件夹不能是资源库的数据目录。".to_string(),
        ));
    }

    if segments.is_empty() {
        return Ok(String::new());
    }

    let mut path = PathBuf::new();
    for segment in segments {
        path.push(segment);
    }

    Ok(path.to_string_lossy().into_owned())
}

/// 枚举候选：媒体项及其来源根目录（`None` 表示来源是单个文件）。
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    pub(super) item: MediaItem,
    pub(super) source_root: Option<String>,
}

/// 单个文件的导入计划。
#[derive(Debug, Clone)]
pub(super) struct ImportPlan {
    pub(super) item: MediaItem,
    pub(super) location_kind: MediaLocationKind,
    pub(super) stored_path: String,
    pub(super) full_path: String,
    /// 当文件必须复制或移动到 `full_path` 时为 `true`。
    pub(super) needs_transfer: bool,
    /// 当因资源库中已存在相同文件而跳过移动时为 `true`。
    pub(super) source_left_in_place: bool,
}
