//! 增量更新：复用未变化的本地文件，只从更新 zip 中按需读取变化的条目。
//!
//! 更新清单（经过 Ed25519 签名）可携带目标版本的完整文件列表（路径、大小、
//! SHA-256）。客户端先对照当前安装目录筛选出未变化的文件，直接硬链接/复制到
//! 暂存目录；变化的文件通过 HTTP Range（或本地文件）随机读取更新 zip 的对应
//! 条目，并逐个校验大小与哈希。若服务器不支持 Range、更新包缺少条目或校验
//! 失败，调用方会回退到原有的完整 zip 下载流程。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::http;
use crate::manifest::UpdateFile;
use crate::package::{APP_DIR_NAME, APP_EXE_NAME, FILES_MANIFEST_NAME};
use crate::verify;
use crate::{UpdateInfo, UpdatePhase, UpdateProgress};

/// Size of each random-access block fetched from a remote update zip.
const BLOCK_SIZE: u64 = 256 * 1024;
const MAX_CACHED_BLOCKS: usize = 32;

struct RemoteZipReader<'a> {
    source: String,
    size: u64,
    pos: u64,
    local: Option<File>,
    cache: BTreeMap<u64, Vec<u8>>,
    downloaded: Arc<AtomicU64>,
    visited_blocks: Arc<Mutex<BTreeSet<u64>>>,
    cancel: &'a AtomicBool,
}

impl<'a> RemoteZipReader<'a> {
    fn open(
        source: &str,
        expected_size: u64,
        downloaded: Arc<AtomicU64>,
        visited_blocks: Arc<Mutex<BTreeSet<u64>>>,
        cancel: &'a AtomicBool,
    ) -> Result<Self, String> {
        let (local, size) = if let Some(path) = http::local_path_from_source(source) {
            let file = File::open(&path)
                .map_err(|error| format!("无法打开更新包 {}：{error}", path.display()))?;
            let size = file
                .metadata()
                .map_err(|error| format!("无法读取更新包信息：{error}"))?
                .len();
            (Some(file), size)
        } else {
            if expected_size == 0 {
                return Err("更新清单缺少更新包大小，无法增量下载".to_string());
            }
            (None, expected_size)
        };
        Ok(Self {
            source: source.to_string(),
            size,
            pos: 0,
            local,
            cache: BTreeMap::new(),
            downloaded,
            visited_blocks,
            cancel,
        })
    }

    fn is_local(&self) -> bool {
        self.local.is_some()
    }
}

impl Read for RemoteZipReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                crate::cancelled_error(),
            ));
        }
        if buf.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        let max = ((self.size - self.pos) as usize).min(buf.len());
        if let Some(file) = &mut self.local {
            file.seek(SeekFrom::Start(self.pos))
                .map_err(|error| io::Error::other(format!("定位更新包失败：{error}")))?;
            let read = file.read(&mut buf[..max])?;
            self.pos += read as u64;
            return Ok(read);
        }

        let mut written = 0usize;
        while written < max {
            let block_index = self.pos / BLOCK_SIZE;
            let block_start = block_index * BLOCK_SIZE;
            let block_len = (self.size - block_start).min(BLOCK_SIZE) as usize;
            if !self.cache.contains_key(&block_index) {
                let data = http::fetch_range(&self.source, block_start, block_len, self.cancel)
                    .map_err(io::Error::other)?;
                {
                    let mut visited = self
                        .visited_blocks
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if visited.insert(block_index) {
                        self.downloaded
                            .fetch_add(data.len() as u64, Ordering::Relaxed);
                    }
                }
                if self.cache.len() >= MAX_CACHED_BLOCKS
                    && let Some((&oldest, _)) = self.cache.iter().next()
                {
                    self.cache.remove(&oldest);
                }
                self.cache.insert(block_index, data);
            }
            let data = &self.cache[&block_index];
            let offset = (self.pos - block_start) as usize;
            let take = (max - written).min(data.len() - offset);
            buf[written..written + take].copy_from_slice(&data[offset..offset + take]);
            written += take;
            self.pos += take as u64;
        }
        Ok(written)
    }
}

impl Seek for RemoteZipReader<'_> {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                crate::cancelled_error(),
            ));
        }
        let new_position = match style {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::Current(offset) => i128::from(self.pos) + i128::from(offset),
            SeekFrom::End(offset) => i128::from(self.size) + i128::from(offset),
        };
        if new_position < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start of update package",
            ));
        }
        self.pos = new_position as u64;
        Ok(self.pos)
    }
}

fn link_or_copy(source: &Path, destination: &Path) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建更新目录 {}：{error}", parent.display()))?;
    }
    if fs::hard_link(source, destination).is_ok() {
        return Ok(());
    }
    fs::copy(source, destination).map(|_| ()).map_err(|error| {
        format!(
            "无法复用文件 {} -> {}：{error}",
            source.display(),
            destination.display()
        )
    })
}

fn block_len(size: u64, index: u64) -> u64 {
    let start = index.saturating_mul(BLOCK_SIZE);
    size.saturating_sub(start).min(BLOCK_SIZE)
}

fn blocks_for_range(size: u64, start: u64, end: u64, blocks: &mut BTreeSet<u64>) {
    if size == 0 || end <= start || start >= size {
        return;
    }
    let end = end.min(size);
    if end <= start {
        return;
    }
    let first = start / BLOCK_SIZE;
    let last = (end - 1) / BLOCK_SIZE;
    for index in first..=last {
        blocks.insert(index);
    }
}

fn download_changed_from_url(
    info: &UpdateInfo,
    source: &str,
    changed: &[UpdateFile],
    reused_files: usize,
    root: &Path,
    progress: &(dyn Fn(UpdateProgress) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<(u64, u64), String> {
    if root.exists() {
        fs::remove_dir_all(root).map_err(|error| format!("无法清理旧的更新暂存目录：{error}"))?;
    }
    fs::create_dir_all(root).map_err(|error| format!("无法创建更新暂存目录：{error}"))?;

    let downloaded = Arc::new(AtomicU64::new(0));
    let visited_blocks = Arc::new(Mutex::new(BTreeSet::new()));
    let reader = RemoteZipReader::open(
        source,
        info.size,
        Arc::clone(&downloaded),
        Arc::clone(&visited_blocks),
        cancel,
    )?;
    let package_size = reader.size;
    let is_local = reader.is_local();
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|error| format!("更新包不是有效的 zip：{error}"))?;

    let mut entry_indices = BTreeMap::new();
    for index in 0..archive.len() {
        let Some(raw_name) = archive.name_for_index(index) else {
            continue;
        };
        let normalized = raw_name.replace('\\', "/");
        if let Some(relative) = normalized.strip_prefix(&format!("{APP_DIR_NAME}/")) {
            entry_indices.insert(relative.to_string(), index);
        }
    }

    let files_total = changed.len();
    let emit = |phase: UpdatePhase,
                downloaded_now: u64,
                total_now: u64,
                files_done: usize,
                current_file: Option<String>| {
        progress(UpdateProgress {
            phase,
            downloaded: downloaded_now,
            total: total_now,
            incremental: true,
            files_done,
            files_total,
            current_file,
            reused_files,
            changed_files: files_total,
        });
    };

    let mut entry_ranges = Vec::with_capacity(files_total);
    let mut uncompressed_total = 0u64;
    for file in changed {
        let Some(&index) = entry_indices.get(&file.path) else {
            return Err(format!("更新包缺少文件 {APP_DIR_NAME}/{}", file.path));
        };
        let entry = archive
            .by_index(index)
            .map_err(|error| format!("读取更新包条目 {} 失败：{error}", file.path))?;
        if entry.size() != file.size {
            return Err(format!(
                "更新包中 {APP_DIR_NAME}/{} 的大小与清单不一致",
                file.path
            ));
        }
        let compressed = entry.compressed_size();
        uncompressed_total = uncompressed_total.saturating_add(file.size);
        let start = entry.header_start();
        let end = entry.data_start().saturating_add(compressed);
        entry_ranges.push((start, end));
        drop(entry);
    }

    // For remote packages, report the exact number of block bytes that will be
    // fetched (changed entries + already-read zip metadata), so the progress
    // bar cannot hit 100% early because of 256 KiB block padding.
    let total_for_progress = if is_local {
        uncompressed_total.max(1)
    } else {
        let mut blocks = BTreeSet::new();
        for &(start, end) in &entry_ranges {
            blocks_for_range(package_size, start, end, &mut blocks);
        }
        {
            let visited = visited_blocks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            blocks.extend(visited.iter().copied());
        }
        blocks
            .into_iter()
            .map(|index| block_len(package_size, index))
            .sum::<u64>()
            .max(1)
    };

    emit(UpdatePhase::Downloading, 0, total_for_progress, 0, None);
    let downloaded_now = || {
        if is_local {
            0
        } else {
            downloaded.load(Ordering::Relaxed).min(total_for_progress)
        }
    };
    if !is_local {
        emit(
            UpdatePhase::Downloading,
            downloaded_now(),
            total_for_progress,
            0,
            None,
        );
    }

    let mut buffer = vec![0u8; 64 * 1024];
    let mut local_done = 0u64;
    for (file_index, file) in changed.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::cancelled_error());
        }
        let name = format!("{APP_DIR_NAME}/{}", file.path);
        let index = entry_indices[&file.path];
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取更新包条目 {name} 失败：{error}"))?;
        let destination = root.join(&file.path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("无法创建更新目录 {}：{error}", parent.display()))?;
        }
        let mut output = File::create(&destination)
            .map_err(|error| format!("无法写入更新文件 {}：{error}", destination.display()))?;
        let mut hasher = Sha256::new();
        let mut written = 0u64;
        let started_done = if is_local {
            local_done
        } else {
            downloaded_now()
        };
        emit(
            UpdatePhase::Downloading,
            started_done,
            total_for_progress,
            file_index,
            Some(file.path.clone()),
        );
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::cancelled_error());
            }
            let read = entry
                .read(&mut buffer)
                .map_err(|error| format!("读取更新条目 {name} 失败：{error}"))?;
            if read == 0 {
                break;
            }
            if written.saturating_add(read as u64) > file.size {
                return Err(format!("更新文件解压后大小超过清单声明：{}", file.path));
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("写入更新文件 {} 失败：{error}", destination.display()))?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            let done = if is_local {
                (local_done + written).min(total_for_progress)
            } else {
                downloaded_now()
            };
            emit(
                UpdatePhase::Downloading,
                done,
                total_for_progress,
                file_index,
                Some(file.path.clone()),
            );
        }
        output
            .flush()
            .map_err(|error| format!("保存更新文件 {} 失败：{error}", destination.display()))?;
        if written != file.size {
            return Err(format!("更新文件大小校验失败：{}", file.path));
        }
        let actual = verify::hex_encode(&hasher.finalize());
        if actual != file.sha256 {
            return Err(format!("更新文件校验失败：{}", file.path));
        }
        local_done = local_done.saturating_add(written);
        let completed_done = if is_local {
            local_done.min(total_for_progress)
        } else {
            downloaded_now()
        };
        emit(
            UpdatePhase::Downloading,
            completed_done,
            total_for_progress,
            file_index + 1,
            None,
        );
    }
    emit(
        UpdatePhase::Downloading,
        total_for_progress,
        total_for_progress,
        files_total,
        None,
    );
    Ok((total_for_progress, total_for_progress))
}

/// Build `<work_dir>/stage/FrameShelf` incrementally from `install_dir`.
pub fn stage_incremental(
    info: &UpdateInfo,
    install_dir: &Path,
    work_dir: &Path,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    stage_incremental_with_progress(
        info,
        install_dir,
        work_dir,
        &|update: UpdateProgress| progress(update.downloaded, update.total),
        cancel,
    )
}

/// Detailed-progress variant of [`stage_incremental`].
pub fn stage_incremental_with_progress(
    info: &UpdateInfo,
    install_dir: &Path,
    work_dir: &Path,
    progress: &(dyn Fn(UpdateProgress) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let result = stage_incremental_impl(info, install_dir, work_dir, progress, cancel);
    // Errors produced by the zip reader / HTTP layer may wrap the original cancellation
    // message; map them back to the canonical cancellation error so the caller does not
    // mistake a cancelled incremental attempt for a failure and re-download the full zip.
    if result.is_err() && cancel.load(Ordering::Relaxed) {
        return Err(crate::cancelled_error());
    }
    result
}

fn stage_incremental_impl(
    info: &UpdateInfo,
    install_dir: &Path,
    work_dir: &Path,
    progress: &(dyn Fn(UpdateProgress) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    if !install_dir.is_dir() {
        return Err("安装目录不存在".to_string());
    }
    let mut targets: BTreeMap<String, UpdateFile> = BTreeMap::new();
    for file in &info.files {
        targets.insert(file.path.clone(), file.clone());
    }
    if targets.is_empty() {
        return Err("更新清单缺少文件列表".to_string());
    }

    let total_targets = targets.len();
    progress(UpdateProgress {
        phase: UpdatePhase::Preparing,
        incremental: true,
        files_done: 0,
        files_total: total_targets,
        ..UpdateProgress::default()
    });

    let mut reused = Vec::new();
    let mut changed = Vec::new();
    for (checked, (path, file)) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::cancelled_error());
        }
        progress(UpdateProgress {
            phase: UpdatePhase::Preparing,
            incremental: true,
            files_done: checked,
            files_total: total_targets,
            current_file: Some(path.clone()),
            reused_files: reused.len(),
            changed_files: changed.len(),
            ..UpdateProgress::default()
        });
        let local = install_dir.join(path);
        let same = local.is_file()
            && fs::metadata(&local)
                .map(|meta| meta.len() == file.size)
                .unwrap_or(false)
            && verify::sha256_file(&local)
                .map(|hash| hash == file.sha256)
                .unwrap_or(false);
        if same {
            reused.push(path.clone());
        } else {
            changed.push(file.clone());
        }
    }
    progress(UpdateProgress {
        phase: UpdatePhase::Preparing,
        incremental: true,
        files_done: total_targets,
        files_total: total_targets,
        reused_files: reused.len(),
        changed_files: changed.len(),
        ..UpdateProgress::default()
    });

    let stage_root = work_dir.join("stage");
    if stage_root.exists() {
        fs::remove_dir_all(&stage_root)
            .map_err(|error| format!("无法清理旧的更新暂存目录：{error}"))?;
    }
    let root = stage_root.join(APP_DIR_NAME);
    fs::create_dir_all(&root).map_err(|error| format!("无法创建更新暂存目录：{error}"))?;

    let mut final_bytes = (1u64, 1u64);
    if changed.is_empty() {
        progress(UpdateProgress {
            phase: UpdatePhase::Staging,
            downloaded: 1,
            total: 1,
            incremental: true,
            reused_files: reused.len(),
            changed_files: 0,
            ..UpdateProgress::default()
        });
    } else {
        let mut errors = Vec::new();
        let mut downloaded_ok = false;
        for source in &info.urls {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::cancelled_error());
            }
            match download_changed_from_url(
                info,
                source,
                &changed,
                reused.len(),
                &root,
                progress,
                cancel,
            ) {
                Ok(bytes) => {
                    final_bytes = bytes;
                    downloaded_ok = true;
                    break;
                }
                Err(error) => {
                    if crate::is_cancelled_error(&error)
                        || cancel.load(std::sync::atomic::Ordering::Relaxed)
                    {
                        return Err(crate::cancelled_error());
                    }
                    errors.push(format!("{source}：{error}"));
                }
            }
        }
        if !downloaded_ok {
            let detail = if errors.is_empty() {
                "没有可用的下载地址".to_string()
            } else {
                errors.join("；")
            };
            return Err(format!("增量下载失败：{detail}"));
        }
        progress(UpdateProgress {
            phase: UpdatePhase::Staging,
            downloaded: final_bytes.0,
            total: final_bytes.1,
            incremental: true,
            files_done: changed.len(),
            files_total: changed.len(),
            reused_files: reused.len(),
            changed_files: changed.len(),
            ..UpdateProgress::default()
        });
    }

    for path in &reused {
        let local = install_dir.join(path);
        let destination = root.join(path);
        link_or_copy(&local, &destination)?;
    }

    let mut manifest_text = String::new();
    for (path, file) in &targets {
        manifest_text.push_str(&format!("{}  {}\n", file.sha256, path));
    }
    fs::write(root.join(FILES_MANIFEST_NAME), manifest_text)
        .map_err(|error| format!("无法写入 {FILES_MANIFEST_NAME}：{error}"))?;

    for path in targets.keys() {
        if !root.join(path).is_file() {
            return Err(format!("更新暂存目录缺少文件：{path}"));
        }
    }
    if !root.join(APP_EXE_NAME).is_file() {
        return Err(format!("更新包缺少 {APP_EXE_NAME}"));
    }
    Ok(root)
}
