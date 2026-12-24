//! 更新包解压与完整性校验。
//!
//! 更新包 zip 的固定布局：
//! ```text
//! FrameShelf/
//!   frameshelf.exe
//!   libmpv-2.dll
//!   ...
//!   files.sha256      # `<sha256>  <相对路径>`（相对于 FrameShelf/）
//! ```
//! 解压时拒绝绝对路径/`..` 路径穿越、符号链接，并校验 `files.sha256`
//! 覆盖包内全部文件且哈希逐一匹配。

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};

use crate::verify::sha256_file;

pub const FILES_MANIFEST_NAME: &str = "files.sha256";
pub const APP_DIR_NAME: &str = "FrameShelf";
pub const APP_EXE_NAME: &str = "frameshelf.exe";

/// Parse a `sha256sum`-style manifest (`<hex64>  <relative path>`).
pub fn parse_files_manifest(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut entries = BTreeMap::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let (hash, path) = line
            .split_once("  ")
            .or_else(|| line.split_once(" *"))
            .ok_or_else(|| format!("files.sha256 第 {} 行格式无效", index + 1))?;
        let hash = hash.trim().to_ascii_lowercase();
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("files.sha256 第 {} 行哈希无效", index + 1));
        }
        let normalized = normalize_relative_path(path)?;
        if entries.insert(normalized.clone(), hash).is_some() {
            return Err(format!("files.sha256 包含重复路径：{normalized}"));
        }
    }
    if entries.is_empty() {
        return Err("files.sha256 为空".to_string());
    }
    Ok(entries)
}

pub(crate) fn normalize_relative_path(path: &str) -> Result<String, String> {
    let cleaned = path.trim().trim_start_matches("./").replace('\\', "/");
    if cleaned.is_empty() {
        return Err("files.sha256 包含空路径".to_string());
    }
    let relative = Path::new(&cleaned);
    if relative.is_absolute() {
        return Err(format!("files.sha256 路径不能是绝对路径：{path}"));
    }
    for component in relative.components() {
        match component {
            Component::Normal(_) => {}
            _ => return Err(format!("files.sha256 路径无效：{path}")),
        }
    }
    Ok(cleaned)
}

/// Extract `zip_path` into `extract_root` and verify its contents.
///
/// Returns the single top-level directory (normally `extract_root/FrameShelf`).
pub fn verify_and_extract(zip_path: &Path, extract_root: &Path) -> Result<PathBuf, String> {
    let file = File::open(zip_path)
        .map_err(|error| format!("无法打开更新包 {}：{error}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| format!("更新包不是有效的 zip：{error}"))?;
    std::fs::create_dir_all(extract_root)
        .map_err(|error| format!("无法创建更新暂存目录：{error}"))?;

    let mut top_level: Option<String> = None;
    let mut file_entries: Vec<(String, PathBuf)> = Vec::new();
    let mut saw_any = false;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取更新包条目失败：{error}"))?;
        // `enclosed_name` rejects absolute paths and `..` traversal.
        let Some(enclosed) = entry.enclosed_name() else {
            return Err(format!("更新包包含不安全的路径：{}", entry.name()));
        };
        let mut components = enclosed.components();
        let Some(Component::Normal(first)) = components.next() else {
            return Err(format!("更新包条目路径无效：{}", entry.name()));
        };
        let first = first.to_string_lossy().into_owned();
        if first != APP_DIR_NAME {
            return Err(format!(
                "更新包根目录必须为 {APP_DIR_NAME}/，实际为：{}",
                entry.name()
            ));
        }
        if let Some(existing) = &top_level {
            if existing != &first {
                return Err("更新包包含多个顶层目录".to_string());
            }
        } else {
            top_level = Some(first.clone());
        }
        saw_any = true;

        if entry.is_dir() {
            continue;
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(format!("更新包不允许包含符号链接：{}", entry.name()));
        }
        let destination = extract_root.join(&enclosed);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("无法创建更新目录 {}：{error}", parent.display()))?;
        }
        let mut output = File::create(&destination)
            .map_err(|error| format!("无法写入更新文件 {}：{error}", destination.display()))?;
        std::io::copy(&mut entry, &mut output)
            .map_err(|error| format!("解压更新文件失败 {}：{error}", destination.display()))?;
        let relative = enclosed
            .strip_prefix(APP_DIR_NAME)
            .map_err(|_| "更新包路径异常".to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        file_entries.push((relative, destination));
    }

    if !saw_any {
        return Err("更新包为空".to_string());
    }
    let root = extract_root.join(APP_DIR_NAME);
    if !root.is_dir() {
        return Err("更新包缺少 FrameShelf 目录".to_string());
    }

    let manifest_path = root.join(FILES_MANIFEST_NAME);
    let manifest_text = std::fs::read_to_string(&manifest_path).map_err(|error| {
        format!(
            "更新包缺少 {FILES_MANIFEST_NAME}（{}）：{error}",
            manifest_path.display()
        )
    })?;
    let expected = parse_files_manifest(&manifest_text)?;

    for (relative, path) in &file_entries {
        if relative == FILES_MANIFEST_NAME {
            continue;
        }
        if !expected.contains_key(relative) {
            return Err(format!(
                "更新包包含未在 files.sha256 中登记的文件：{relative}"
            ));
        }
        let actual = sha256_file(path)?;
        if actual != expected[relative] {
            return Err(format!("更新文件校验失败：{relative}"));
        }
    }
    for relative in expected.keys() {
        if relative == FILES_MANIFEST_NAME {
            continue;
        }
        if !root.join(relative).is_file() {
            return Err(format!("更新包缺少 files.sha256 中登记的文件：{relative}"));
        }
    }
    if !root.join(APP_EXE_NAME).is_file() {
        return Err(format!("更新包缺少 {APP_EXE_NAME}"));
    }
    Ok(root)
}

/// Verify an already staged installation directory against its own `files.sha256`.
///
/// Used by the update helper right before switching directories: the staged
/// payload is re-hashed in place so a tampered staging directory can never be
/// installed. Extra files are tolerated here (the caller may have merged
/// preserved content); every file listed in the manifest must exist and match.
pub fn verify_staged_directory(root: &Path) -> Result<(), String> {
    let manifest_path = root.join(FILES_MANIFEST_NAME);
    let manifest_text = std::fs::read_to_string(&manifest_path).map_err(|error| {
        format!(
            "暂存目录缺少 {FILES_MANIFEST_NAME}（{}）：{error}",
            manifest_path.display()
        )
    })?;
    let expected = parse_files_manifest(&manifest_text)?;

    for (relative, hash) in &expected {
        let path = root.join(relative);
        if !path.is_file() {
            return Err(format!("暂存目录缺少更新文件：{relative}"));
        }
        if sha256_file(&path)? != *hash {
            return Err(format!("暂存目录中的更新文件校验失败：{relative}"));
        }
    }

    if !root.join(APP_EXE_NAME).is_file() {
        return Err(format!("暂存目录缺少 {APP_EXE_NAME}"));
    }
    Ok(())
}

/// Verify a staged directory strictly against the signed manifest file list.
///
/// Unlike [`verify_staged_directory`] (which trusts the payload's own
/// `files.sha256`), every regular file except `files.sha256` must appear in
/// `expected` with a matching SHA-256 hash and every expected file must exist.
pub fn verify_staged_against_files(
    root: &Path,
    expected: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut actual = BTreeMap::new();
    collect_actual_files(root, root, &mut actual)?;

    for (relative, hash) in &actual {
        if relative == FILES_MANIFEST_NAME {
            continue;
        }
        let Some(expected_hash) = expected.get(relative) else {
            return Err(format!("暂存目录包含未在签名清单中登记的文件：{relative}"));
        };
        if hash != expected_hash {
            return Err(format!("暂存目录中的更新文件校验失败：{relative}"));
        }
    }
    for relative in expected.keys() {
        if !actual.contains_key(relative) {
            return Err(format!("暂存目录缺少签名清单登记的文件：{relative}"));
        }
    }
    if !expected.contains_key(APP_EXE_NAME) {
        return Err(format!("签名清单缺少 {APP_EXE_NAME}"));
    }
    if actual.contains_key(FILES_MANIFEST_NAME) {
        let manifest_path = root.join(FILES_MANIFEST_NAME);
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|error| format!("无法读取 {FILES_MANIFEST_NAME}：{error}"))?;
        let payload_manifest = parse_files_manifest(&text)?;
        if payload_manifest.keys().collect::<Vec<_>>() != expected.keys().collect::<Vec<_>>()
            || payload_manifest
                .iter()
                .any(|(path, hash)| expected.get(path) != Some(hash))
        {
            return Err(format!(
                "暂存目录中的 {FILES_MANIFEST_NAME} 与签名清单不一致"
            ));
        }
    }
    Ok(())
}

fn collect_actual_files(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    for entry in std::fs::read_dir(dir)
        .map_err(|error| format!("无法读取目录 {}：{error}", dir.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("暂存目录不允许包含符号链接：{}", path.display()));
        }
        if metadata.is_dir() {
            collect_actual_files(root, &path, out)?;
        } else if metadata.is_file() {
            let relative = path
                .strip_prefix(root)
                .map_err(|_| "路径异常".to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(relative, sha256_file(&path)?);
        }
    }
    Ok(())
}

/// Extract the update package into `<work_dir>/stage`.
pub fn stage_update_package(zip_path: &Path, work_dir: &Path) -> Result<PathBuf, String> {
    let stage_root = work_dir.join("stage");
    if stage_root.exists() {
        std::fs::remove_dir_all(&stage_root)
            .map_err(|error| format!("无法清理旧的更新暂存目录：{error}"))?;
    }
    verify_and_extract(zip_path, &stage_root)
}

/// Flush a `BufReader`-based helper used by tests to read first lines.
#[allow(dead_code)]
fn _read_lines(reader: impl Read) -> Vec<String> {
    BufReader::new(reader)
        .lines()
        .map_while(Result::ok)
        .collect()
}

/// Append all regular files under `root` into a `files.sha256` manifest text.
pub fn build_files_manifest(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort();
    let mut out = String::new();
    for (relative, path) in files {
        if relative == FILES_MANIFEST_NAME {
            continue;
        }
        let hash = sha256_file(&path)?;
        out.push_str(&format!("{hash}  {relative}\n"));
    }
    Ok(out)
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| format!("无法读取目录 {}：{error}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out)?;
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)
                .map_err(|_| "路径异常".to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            out.push((relative, path));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    fn build_valid_package(dir: &Path) -> PathBuf {
        let app_dir = dir.join("FrameShelf");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(app_dir.join("frameshelf.exe"), b"new-exe").unwrap();
        std::fs::write(app_dir.join("data.txt"), b"hello").unwrap();
        let manifest = build_files_manifest(&app_dir).unwrap();
        let zip_path = dir.join("update.zip");
        write_zip(
            &zip_path,
            &[
                ("FrameShelf/frameshelf.exe", b"new-exe"),
                ("FrameShelf/data.txt", b"hello"),
                ("FrameShelf/files.sha256", manifest.as_bytes()),
            ],
        );
        zip_path
    }

    #[test]
    fn extracts_and_verifies_valid_package() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = build_valid_package(dir.path());
        let work = dir.path().join("work");
        let root = stage_update_package(&zip_path, &work).unwrap();
        assert_eq!(root, work.join("stage").join("FrameShelf"));
        assert_eq!(
            std::fs::read(root.join("frameshelf.exe")).unwrap(),
            b"new-exe"
        );
        assert_eq!(std::fs::read(root.join("data.txt")).unwrap(), b"hello");
    }

    #[test]
    fn rejects_tampered_file_hash() {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("FrameShelf");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(app_dir.join("frameshelf.exe"), b"new-exe").unwrap();
        let manifest = build_files_manifest(&app_dir).unwrap();
        let zip_path = dir.path().join("update.zip");
        write_zip(
            &zip_path,
            &[
                ("FrameShelf/frameshelf.exe", b"tampered"),
                ("FrameShelf/files.sha256", manifest.as_bytes()),
            ],
        );
        let error = stage_update_package(&zip_path, &dir.path().join("work")).unwrap_err();
        assert!(
            error.contains("校验失败") || error.contains("缺少"),
            "{error}"
        );
    }

    #[test]
    fn rejects_unlisted_file_and_path_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("FrameShelf");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(app_dir.join("frameshelf.exe"), b"new-exe").unwrap();
        let manifest = build_files_manifest(&app_dir).unwrap();
        let zip_path = dir.path().join("extra.zip");
        write_zip(
            &zip_path,
            &[
                ("FrameShelf/frameshelf.exe", b"new-exe"),
                ("FrameShelf/extra.dll", b"evil"),
                ("FrameShelf/files.sha256", manifest.as_bytes()),
            ],
        );
        let error = stage_update_package(&zip_path, &dir.path().join("work")).unwrap_err();
        assert!(error.contains("未在 files.sha256 中登记"), "{error}");

        let traversal = dir.path().join("evil.zip");
        write_zip(&traversal, &[("../escape.txt", b"x")]);
        assert!(stage_update_package(&traversal, &dir.path().join("work2")).is_err());
    }
}
