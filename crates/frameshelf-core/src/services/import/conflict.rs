use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use crate::error::{Error, Result};
use crate::models::MediaItem;
use crate::services::file_ops::COPY_BUFFER_SIZE;

use super::paths::path_key;
use super::timestamp::parse_timestamp;

/// 判断目标文件与源文件是否相同。
///
/// 只有大小、完整精度的修改时间和文件内容都一致才视为相同文件（从而跳过传输）；
/// 任何一项无法确认时都按重名冲突处理，绝不把不同的内容当成同一个文件。
pub(super) fn is_same_file(target: &Path, source: &MediaItem) -> bool {
    let Ok(metadata) = fs::metadata(target) else {
        return false;
    };
    let Ok(target_modified) = metadata.modified() else {
        return false;
    };
    let Some(source_modified) = parse_timestamp(&source.last_write_time) else {
        return false;
    };

    if i64::try_from(metadata.len()) != Ok(source.size_bytes) {
        return false;
    }
    if target_modified != source_modified {
        return false;
    }

    files_have_same_content(target, Path::new(&source.file_path)).unwrap_or(false)
}

/// 逐字节比较两个文件的内容。
fn files_have_same_content(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left_file = File::open(left)?;
    let mut right_file = File::open(right)?;
    let mut left_buffer = vec![0u8; COPY_BUFFER_SIZE];
    let mut right_buffer = vec![0u8; COPY_BUFFER_SIZE];

    loop {
        let left_read = read_full(&mut left_file, &mut left_buffer)?;
        let right_read = read_full(&mut right_file, &mut right_buffer)?;
        if left_read != right_read || left_buffer[..left_read] != right_buffer[..right_read] {
            return Ok(false);
        }
        if left_read == 0 {
            return Ok(true);
        }
    }
}

/// 读满缓冲区或到达文件末尾。
fn read_full(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = file.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// 在目标目录中寻找空闲文件名：`名称 (1).扩展名`、`名称 (2).扩展名`……
pub(super) fn find_free_target_path(
    desired_path: &str,
    claimed_targets: &HashSet<String>,
) -> Result<String> {
    let desired = Path::new(desired_path);
    let stem = desired
        .file_stem()
        .ok_or_else(|| Error::Invalid(format!("无效的目标路径：{desired_path}")))?
        .to_string_lossy()
        .into_owned();
    let extension = desired
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();

    for index in 1u64.. {
        let candidate = desired.with_file_name(format!("{stem} ({index}){extension}"));
        let candidate_text = candidate.to_string_lossy().into_owned();

        if !Path::new(&candidate_text).is_file()
            && !claimed_targets.contains(&path_key(&candidate_text))
        {
            return Ok(candidate_text);
        }
    }

    unreachable!("空闲文件名查找不会无限循环")
}
