//! 增量更新：复用未变化的本地文件，只从更新 zip 中按需读取变化的条目。
//!
//! 更新清单（经过 Ed25519 签名）可携带目标版本的完整文件列表（路径、大小、
//! SHA-256）。客户端先对照当前安装目录筛选出未变化的文件，直接硬链接/复制到
//! 暂存目录；变化的文件通过 HTTP Range（或本地文件）随机读取更新 zip 的对应
//! 条目，并逐个校验大小与哈希。若服务器不支持 Range、更新包缺少条目或校验
//! 失败，调用方会回退到原有的完整 zip 下载流程。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::http;
use crate::manifest::UpdateFile;
use crate::package::{APP_DIR_NAME, APP_EXE_NAME, FILES_MANIFEST_NAME};
use crate::verify;
use crate::UpdateInfo;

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
    cancel: &'a AtomicBool,
}

impl<'a> RemoteZipReader<'a> {
    fn open(
        source: &str,
        expected_size: u64,
        downloaded: Arc<AtomicU64>,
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
            cancel,
        })
    }
}

impl Read for RemoteZipReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        let max = ((self.size - self.pos) as usize).min(buf.len());
        if let Some(file) = &mut self.local {
            file.seek(SeekFrom::Start(self.pos))
                .map_err(|error| io::Error::other(format!("定位更新包失败：{error}")))?;
            let read = file.read(&mut buf[..max])?;
            self.pos += read as u64;
            self.downloaded.fetch_add(read as u64, Ordering::Relaxed);
            return Ok(read);
        }

        let mut written = 0usize;
        while written < max {
            let block_index = self.pos / BLOCK_SIZE;
            let block_start = block_index * BLOCK_SIZE;
            let block_len = (self.size - block_start).min(BLOCK_SIZE) as usize;
            if !self.cache.contains_key(&block_index) {
                let data = http::fetch_range(
                    &self.source,
                    block_start,
                    block_len,
                    self.cancel,
                )
                .map_err(io::Error::other)?;
                self.downloaded
                    .fetch_add(data.len() as u64, Ordering::Relaxed);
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
    fs::copy(source, destination)
        .map(|_| ())
        .map_err(|error| {
            format!(
                "无法复用文件 {} -> {}：{error}",
                source.display(),
                destination.display()
            )
        })
}

fn download_changed_from_url(
    info: &UpdateInfo,
    source: &str,
    changed: &[UpdateFile],
    root: &Path,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<(), String> {
    if root.exists() {
        fs::remove_dir_all(root)
            .map_err(|error| format!("无法清理旧的更新暂存目录：{error}"))?;
    }
    fs::create_dir_all(root)
        .map_err(|error| format!("无法创建更新暂存目录：{error}"))?;

    let downloaded = Arc::new(AtomicU64::new(0));
    let reader = RemoteZipReader::open(source, info.size, Arc::clone(&downloaded), cancel)?;
    let mut archive = zip::ZipArchive::new(reader)
        .map_err(|error| format!("更新包不是有效的 zip：{error}"))?;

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

    let mut total_compressed = 0u64;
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
        total_compressed = total_compressed.saturating_add(entry.compressed_size());
    }
    let total_for_progress = total_compressed.max(1);
    progress(0, total_for_progress);

    let mut buffer = vec![0u8; 64 * 1024];
    for file in changed {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消".to_string());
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
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".to_string());
            }
            let read = entry
                .read(&mut buffer)
                .map_err(|error| format!("读取更新条目 {name} 失败：{error}"))?;
            if read == 0 {
                break;
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("写入更新文件 {} 失败：{error}", destination.display()))?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            let done = downloaded
                .load(Ordering::Relaxed)
                .min(total_for_progress);
            progress(done, total_for_progress);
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
    }
    progress(total_compressed.max(1), total_for_progress);
    Ok(())
}

/// Build `<work_dir>/stage/FrameShelf` incrementally from `install_dir`.
pub fn stage_incremental(
    info: &UpdateInfo,
    install_dir: &Path,
    work_dir: &Path,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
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

    let mut reused = Vec::new();
    let mut changed = Vec::new();
    for (path, file) in &targets {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消".to_string());
        }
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

    let stage_root = work_dir.join("stage");
    if stage_root.exists() {
        fs::remove_dir_all(&stage_root)
            .map_err(|error| format!("无法清理旧的更新暂存目录：{error}"))?;
    }
    let root = stage_root.join(APP_DIR_NAME);
    fs::create_dir_all(&root)
        .map_err(|error| format!("无法创建更新暂存目录：{error}"))?;

    if changed.is_empty() {
        progress(1, 1);
    } else {
        let mut errors = Vec::new();
        let mut downloaded_ok = false;
        for source in &info.urls {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".to_string());
            }
            match download_changed_from_url(info, source, &changed, &root, progress, cancel) {
                Ok(()) => {
                    downloaded_ok = true;
                    break;
                }
                Err(error) => {
                    if error == "已取消" {
                        return Err(error);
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
