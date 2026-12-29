use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

use super::paths::default_path_from_local_appdata;
use super::recent::{add_recent_library, equals_ignore_case, remove_recent_library};
use super::sanitize::sanitize;
use super::service::{AppSettingsService, SettingsLoad};
use crate::error::Error;
use crate::models::{AppSettings, AppTheme, Library, RecentLibrary, WindowSize};
use crate::rules::{browse_zoom, column_ratios, duplicate_grouping, playback_rates, rating_note};

mod defaults;
mod legacy;
mod read_write;
mod recent;
mod sanitize;

const LEGACY_FIXTURE: &str = include_str!("../../../../tests/fixtures/legacy-settings.json");
const NOW_ISO: &str = "2026-12-19T08:30:00+00:00";

fn write_file(path: &Path, contents: &str) {
    std::fs::write(path, contents).unwrap();
}

fn service_at(path: &Path) -> AppSettingsService {
    AppSettingsService::new(path).unwrap()
}

fn library_in(workspace: &TempDir, folder: &str, name: &str) -> Library {
    Library::new(
        workspace.path().join(folder).to_string_lossy().into_owned(),
        name,
    )
}

fn bad_path_for(path: &Path) -> PathBuf {
    let mut bad_path = path.as_os_str().to_os_string();
    bad_path.push(".bad");
    PathBuf::from(bad_path)
}

/// 同目录下所有 `<文件名>.bad*` 备份（按名称排序）。
fn bad_files_for(path: &Path) -> Vec<PathBuf> {
    let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
    let prefix = format!("{file_name}.bad");
    let mut found: Vec<PathBuf> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    found.sort();
    found
}

fn directory_entries(directory: &Path) -> Vec<OsString> {
    let mut names: Vec<OsString> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    names
}
