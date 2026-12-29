use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::cancel::CancelToken;
use crate::error::Result;

use super::gate::{Gate, lock};

/// 清理后留空的空间占上限的比例。若恰好清理到上限，之后每写入一张缩略图都要重新
/// 列出整个目录。
const TRIM_TARGET_NUMERATOR: i128 = 9;
const TRIM_TARGET_DENOMINATOR: i128 = 10;

/// 已记录的访问时间可复用多久，之后才重新写入文件。
const ACCESS_WRITE_INTERVAL: Duration = Duration::from_secs(60);

/// 刚交给调用方的缩略图在这段时间内不会被缓存清理删除：调用方可能还没来得及读取它。
const PIN_DURATION: Duration = Duration::from_secs(60);

/// 保护中的缩略图数量达到该值时，先清掉已过期的条目。
const MAX_PINNED_ENTRIES: usize = 4096;

/// 限制资源库内缓存的缩略图所占用的磁盘空间。当缓存超出上限时，优先删除最久未使用的缩略图。
/// 最后访问时间记录在缩略图文件本身上，因此这一顺序在重启、以及其它进程触及缓存之后依然有效。
///
/// 每个缓存目录的大小在两次调用之间以内存方式跟踪，因此检查上限的开销很小；只有当确实需要
/// 清理、或大小仍然未知时，才会列出目录内容。
#[derive(Debug)]
pub struct ThumbnailCache {
    /// 规范化（小写）后的缓存目录 -> 已记录的大小。
    usages: Mutex<HashMap<String, CacheUsage>>,
    /// 规范化（小写）后的缩略图路径 -> 保护截止时刻。
    pinned: Mutex<HashMap<String, Instant>>,
    /// 清理操作串行化（对应旧版 `SemaphoreSlim _trimGate`）。
    trim_gate: Gate,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct CacheUsage {
    bytes: Option<i64>,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    path: PathBuf,
    length: i64,
    last_access: SystemTime,
}

impl ThumbnailCache {
    /// 创建空缓存状态。
    pub fn new() -> Self {
        Self {
            usages: Mutex::new(HashMap::new()),
            pinned: Mutex::new(HashMap::new()),
            trim_gate: Gate::new(),
        }
    }

    /// 保护一张刚交给调用方的缩略图：[`Self::trim`] 在 `PIN_DURATION` 内不会删除它。
    ///
    /// 命中缓存的路径会立即返回给界面，界面随后才去读取并解码；清理若在这之间删掉文件，
    /// 界面会把该记录记为“本次会话不再重试”。新生成的缩略图同样受保护。
    pub fn pin(&self, thumbnail_path: &Path) {
        let mut pinned = lock(&self.pinned);
        let now = Instant::now();

        if pinned.len() >= MAX_PINNED_ENTRIES {
            pinned.retain(|_, until| *until > now);
        }

        pinned.insert(pin_key(thumbnail_path), now + PIN_DURATION);
    }

    fn is_pinned(&self, thumbnail_path: &Path) -> bool {
        let key = pin_key(thumbnail_path);
        let mut pinned = lock(&self.pinned);

        match pinned.get(&key) {
            Some(until) if *until > Instant::now() => true,
            Some(_) => {
                pinned.remove(&key);
                false
            }
            None => false,
        }
    }

    /// 记录某个缩略图被使用过，使它比无人查看的缩略图保留得更久。
    ///
    /// 访问时间写在缩略图文件自身；距上次访问未超过 1 分钟时不再写回，避免频繁写盘。
    /// 任何 IO/权限错误都忽略（访问时间写不进去，只会让该条目看起来更旧）。
    pub fn touch(&self, thumbnail_path: &Path) {
        if thumbnail_path.as_os_str().is_empty() {
            return;
        }

        let Ok(metadata) = fs::metadata(thumbnail_path) else {
            return;
        };

        if !metadata.is_file() {
            return;
        }

        let now = SystemTime::now();

        if let Ok(last_access) = metadata.accessed() {
            match now.duration_since(last_access) {
                Ok(elapsed) if elapsed < ACCESS_WRITE_INTERVAL => return,
                Ok(_) => {}
                // 访问时间在未来：旧版 `now - lastAccess < interval` 为真，直接返回。
                Err(_) => return,
            }
        }

        let Ok(file) = OpenOptions::new().write(true).open(thumbnail_path) else {
            return;
        };

        // 只更新最后访问时间，保留最后写入时间（旧版只调用 File.SetLastAccessTimeUtc）。
        let times = match metadata.modified() {
            Ok(modified) => FileTimes::new().set_accessed(now).set_modified(modified),
            Err(_) => FileTimes::new().set_accessed(now),
        };

        let _ = file.set_times(times);
    }

    /// 记录新增或替换缩略图之后缓存字节数的变化。
    ///
    /// 只有该目录的大小已被记录过时才会更新（与旧版 `Track` 一致），负数结果截断到 0。
    pub fn track(&self, directory: &Path, delta_bytes: i64) {
        let key = usage_key(directory);
        let mut usages = lock(&self.usages);

        if let Some(usage) = usages.get_mut(&key)
            && let Some(total) = usage.bytes
        {
            usage.bytes = Some(total.saturating_add(delta_bytes).max(0));
        }
    }

    /// 返回该目录的缓存当前占用的字节数（重新列出目录并更新内存记录）。
    pub fn get_size(&self, directory: &Path) -> i64 {
        let entries = list_entries(directory);
        let size = entries.iter().map(|entry| entry.length).sum();
        self.set_usage(directory, size);
        size
    }

    /// 当缓存超过 `limit_bytes` 时删除最久未使用的缩略图。返回删除的缩略图数量。
    ///
    /// 上限为零或更小表示不限制缓存大小。若内存中记录的目录大小仍在上限之内，直接返回 0，
    /// 不列出目录；否则列出目录并按最久未使用顺序删除到不超过上限的 90%。
    pub fn enforce_limit(
        &self,
        directory: &Path,
        limit_bytes: i64,
        cancel: &CancelToken,
    ) -> Result<usize> {
        if limit_bytes <= 0 || !self.needs_trim(directory, limit_bytes) {
            return Ok(0);
        }

        // 对应旧版 Task.Run(..., cancellationToken)：排队前已取消时返回取消。
        cancel.check()?;

        // 在本次调用等待期间，另一次调用发起的清理可能已经完成。
        if !self.needs_trim(directory, limit_bytes) {
            return Ok(0);
        }

        self.trim(directory, limit_bytes, cancel)
    }

    /// 列出缓存内容并删除最久未使用的缩略图，直到总大小不超过上限的 90%。
    /// 返回删除的缩略图数量。
    ///
    /// 只统计 `directory` 顶层的 `.jpg` 文件（扩展名比较不区分大小写，不递归）。删除时按
    /// 最后访问时间升序、同一时间按完整路径 Ordinal 升序逐个删除；刚交给调用方、仍在保护期
    /// 内的缩略图（[`Self::pin`]）以及删除失败的条目保留，留待下次清理重试。取消时返回
    /// [`crate::error::Error::Cancelled`]。
    pub fn trim(&self, directory: &Path, limit_bytes: i64, cancel: &CancelToken) -> Result<usize> {
        if limit_bytes <= 0 {
            return Ok(0);
        }

        let _guard = self.trim_gate.acquire(cancel)?;

        let mut entries = list_entries(directory);
        let mut total: i64 = entries.iter().map(|entry| entry.length).sum();
        self.set_usage(directory, total);

        if total <= limit_bytes {
            return Ok(0);
        }

        let target = trim_target(limit_bytes);
        let mut deleted = 0usize;

        // 访问时间最旧的排在前面：最久无人查看的缩略图最先被删除。
        entries.sort_by(|left, right| {
            left.last_access
                .cmp(&right.last_access)
                .then_with(|| compare_path_ordinal(&left.path, &right.path))
        });

        for entry in entries {
            if total <= target {
                break;
            }

            cancel.check()?;

            // 刚交给调用方的缩略图可能还没被读取：跳过，留到保护期结束后再清理。
            if self.is_pinned(&entry.path) {
                continue;
            }

            match fs::remove_file(&entry.path) {
                Ok(()) => {
                    total -= entry.length;
                    deleted += 1;
                }
                Err(_) => {
                    // 正在被使用的缩略图会留在缓存中；下次清理时再重试。
                }
            }
        }

        self.set_usage(directory, total);
        Ok(deleted)
    }

    fn needs_trim(&self, directory: &Path, limit_bytes: i64) -> bool {
        let usages = lock(&self.usages);
        match usages.get(&usage_key(directory)) {
            Some(CacheUsage { bytes: Some(size) }) => *size > limit_bytes,
            _ => true,
        }
    }

    fn set_usage(&self, directory: &Path, bytes: i64) {
        let mut usages = lock(&self.usages);
        let usage = usages.entry(usage_key(directory)).or_default();
        usage.bytes = Some(bytes);
    }
}

fn usage_key(directory: &Path) -> String {
    directory.to_string_lossy().to_lowercase()
}

fn pin_key(thumbnail_path: &Path) -> String {
    thumbnail_path.to_string_lossy().to_lowercase()
}

/// 对应旧版 `(long)(limitBytes * TrimTargetRatio)`（向上限的 90% 取整）。
fn trim_target(limit_bytes: i64) -> i64 {
    ((i128::from(limit_bytes) * TRIM_TARGET_NUMERATOR) / TRIM_TARGET_DENOMINATOR) as i64
}

/// 对应旧版 `StringComparer.Ordinal`：按 UTF-16 码元比较路径字符串。
fn compare_path_ordinal(left: &Path, right: &Path) -> Ordering {
    let left = left.to_string_lossy();
    let right = right.to_string_lossy();
    left.encode_utf16().cmp(right.encode_utf16())
}

/// 只接受 `.jpg` 扩展名（不区分大小写）的普通文件；无法列出的目录按空缓存处理。
fn list_entries(directory: &Path) -> Vec<CacheEntry> {
    let mut entries = Vec::new();
    let Ok(read_dir) = fs::read_dir(directory) else {
        return entries;
    };

    for entry in read_dir.flatten() {
        let path = entry.path();

        if !has_jpg_extension(&path) {
            continue;
        }

        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };

        if !metadata.is_file() {
            continue;
        }

        let last_access = metadata.accessed().unwrap_or(UNIX_EPOCH);
        entries.push(CacheEntry {
            path,
            length: metadata.len() as i64,
            last_access,
        });
    }

    entries
}

pub(super) fn has_jpg_extension(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };

    let bytes = name.as_bytes();
    bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".jpg")
}
