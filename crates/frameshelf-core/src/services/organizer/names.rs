use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::models::Library;

pub(super) const MAX_FOLDER_NAME_LENGTH: usize = 100;
const MAX_FILE_NAME_LENGTH: usize = 255;

const RESERVED_FILE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CLOCK$", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub(super) fn validate_file_name(base_name: &str, extension: &str) -> Result<()> {
    if base_name.is_empty() {
        return Err(Error::Invalid("文件名不能为空。".to_string()));
    }

    if utf16_len(base_name) + utf16_len(extension) > MAX_FILE_NAME_LENGTH {
        return Err(Error::Invalid(format!(
            "文件名不能超过 {MAX_FILE_NAME_LENGTH} 个字符。"
        )));
    }

    if base_name == "." || base_name == ".." {
        return Err(Error::Invalid("文件名无效。".to_string()));
    }

    if base_name.ends_with('.') || base_name.ends_with(' ') {
        return Err(Error::Invalid("文件名不能以句点或空格结尾。".to_string()));
    }

    if base_name.chars().any(is_invalid_file_name_char) {
        return Err(Error::Invalid(
            "文件名不能包含 \\ / : * ? \" < > | 等字符。".to_string(),
        ));
    }

    // Windows 保留第一个点之前的名称，因此“CON”和“CON.txt”都无效。
    let stem = base_name.split('.').next().unwrap_or(base_name);

    if RESERVED_FILE_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(Error::Invalid(format!(
            "“{stem}”是 Windows 保留名称，不能用作文件名。"
        )));
    }

    Ok(())
}

pub(super) fn validate_folder_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::Invalid("文件夹名称不能为空。".to_string()));
    }

    if utf16_len(name) > MAX_FOLDER_NAME_LENGTH {
        return Err(Error::Invalid(format!(
            "文件夹名称不能超过 {MAX_FOLDER_NAME_LENGTH} 个字符。"
        )));
    }

    if name == "." || name == ".." {
        return Err(Error::Invalid("文件夹名称无效。".to_string()));
    }

    if name.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME) {
        return Err(Error::Invalid(format!(
            "“{}”是资源库保留的数据目录名称，不能用作文件夹名。",
            Library::DATA_DIRECTORY_NAME
        )));
    }

    if name.ends_with('.') {
        return Err(Error::Invalid("文件夹名称不能以句点结尾。".to_string()));
    }

    if name.chars().any(is_invalid_file_name_char) {
        return Err(Error::Invalid(
            "文件夹名称不能包含 \\ / : * ? \" < > | 等字符。".to_string(),
        ));
    }

    // Windows 保留第一个点之前的名称，因此“CON”和“CON.txt”都无效。
    let stem = name.split('.').next().unwrap_or(name);

    if RESERVED_FILE_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(Error::Invalid(format!(
            "“{stem}”是 Windows 保留名称，不能用作文件夹名。"
        )));
    }

    Ok(())
}

fn is_invalid_file_name_char(character: char) -> bool {
    (character as u32) < 32
        || matches!(
            character,
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
        )
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// 按 Windows 上 .NET `Path.GetExtension` 的规则提取扩展名（包含前导点）。
pub(super) fn windows_extension(file_name: &str) -> &str {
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

/// 按 Windows 上 .NET `Path.GetFileNameWithoutExtension` 的规则提取不含扩展名的文件名。
pub(super) fn windows_stem(file_name: &str) -> &str {
    let name = match file_name.rfind(['\\', '/']) {
        Some(index) => &file_name[index + 1..],
        None => file_name,
    };

    match name.rfind('.') {
        Some(index) => &name[..index],
        None => name,
    }
}

/// 目标已有同名项时寻找空闲名称：`名称 (1)`、`名称 (2)`……
pub(super) fn find_free_target_path(desired_path: &Path) -> PathBuf {
    let directory = desired_path.parent().unwrap_or_else(|| Path::new(""));
    let file_name = desired_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = windows_stem(&file_name);
    let extension = windows_extension(&file_name);

    for index in 1_u64.. {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));

        if !candidate.exists() {
            return candidate;
        }
    }

    unreachable!("infinite iterator always returns a candidate")
}

pub(super) fn list_entry_names(directory: &Path) -> Result<Vec<String>> {
    let display_name = directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    let entries = fs::read_dir(directory)
        .map_err(|error| Error::Other(format!("无法读取文件夹“{display_name}”：{error}")))?;

    let mut names = Vec::new();

    for entry in entries {
        let entry = entry
            .map_err(|error| Error::Other(format!("无法读取文件夹“{display_name}”：{error}")))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }

    Ok(names)
}
