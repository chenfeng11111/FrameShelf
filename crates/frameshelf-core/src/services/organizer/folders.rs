use std::fs;
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::Library;
use crate::services::path_guard;

use super::names::validate_folder_name;
use super::shared::{normalize_path, path_text};

/// 以资源库相对路径的形式列出资源库文件夹内的每个文件夹，包括不含媒体的文件夹。
///
/// 数据目录（任意层级中名为 `.frameshelf` 的目录，忽略大小写）永远不会被包含在内。
/// 目录联接与符号链接会被列出但不会进入其中；不可读取的目录会被跳过。结果按不区分大小写排序。
pub fn get_folders(library: &Library) -> Result<Vec<String>> {
    let mut folders = Vec::new();
    let mut pending = vec![PathBuf::from(library.root_path())];

    while let Some(current) = pending.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };

            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            let is_directory = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());

            if !is_directory {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();

            if name.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME) {
                continue;
            }

            let Some(relative) = library.try_get_relative_path(&path_text(&path)) else {
                continue;
            };

            if relative == "." {
                continue;
            }

            let reparse = path_guard::is_reparse_point(&path);
            // 指向资源库外部的目录联接/符号链接不列出，避免 UI 显示不可操作的越界文件夹。
            if reparse && !path_guard::is_within_library(library, &path) {
                continue;
            }

            folders.push(relative);

            // 目录联接和符号链接可能指回目录树自身；它们会被列出，但不会进入其中。
            if !reparse {
                pending.push(path);
            }
        }
    }

    folders.sort_by(|left, right| {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right))
    });

    Ok(folders)
}

/// 在 `parent` 下创建文件夹（为 `None` 或空表示资源库根目录），并返回其资源库相对路径。
///
/// 名称会去掉首尾空白并按旧版规则校验；目标必须在资源库内（不能位于数据目录中），
/// 已存在同名文件或文件夹时拒绝。无法创建时返回包含旧版中文提示的 [`Error::Other`]。
pub fn create_folder(
    library: &Library,
    parent: Option<&str>,
    name: &str,
    cancel: &CancelToken,
) -> Result<String> {
    cancel.check()?;

    let trimmed_name = name.trim();
    validate_folder_name(trimmed_name)?;

    let parent = parent.unwrap_or_default().trim();
    let full_path = normalize_path(
        &Path::new(library.root_path())
            .join(parent)
            .join(trimmed_name),
    );

    if !path_guard::is_within_library(library, &full_path) {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    if full_path.exists() {
        return Err(Error::Invalid(format!("文件夹“{trimmed_name}”已存在。")));
    }

    fs::create_dir_all(&full_path)
        .map_err(|error| Error::Other(format!("无法创建文件夹“{trimmed_name}”：{error}")))?;

    Ok(library
        .try_get_relative_path(&path_text(&full_path))
        .unwrap_or_default())
}
