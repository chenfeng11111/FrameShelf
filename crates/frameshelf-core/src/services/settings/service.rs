use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::models::AppSettings;

use super::paths::{default_path_from_local_appdata, is_blank_path, make_absolute};
use super::sanitize::sanitize;

/// 生成临时文件唯一标识的进程内计数器。
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 读写应用级设置文件的服务。
///
/// 服务本身不保存“当前设置”，每次 [`load`](Self::load) 返回清洗后的
/// [`AppSettings`]，每次 [`save`](Self::save) 写入调用方传入的设置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettingsService {
    settings_path: PathBuf,
}

impl AppSettingsService {
    /// 创建一个将设置存储到指定路径的服务。
    ///
    /// 路径不能为空或仅空白；相对路径会基于当前工作目录规范化为绝对路径。
    pub fn new(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();

        if is_blank_path(&path) {
            return Err(Error::Invalid("设置文件路径无效。".to_string()));
        }

        let settings_path = make_absolute(&path)?;
        Ok(Self { settings_path })
    }

    /// 默认设置文件路径：`%LOCALAPPDATA%\FrameShelf\settings.json`。
    ///
    /// 核心层不调用 Windows API（`SHGetKnownFolderPath` 等），只读取环境变量
    /// `LOCALAPPDATA`。变量未设置或为空时返回 `None`，由调用方决定如何提示或回退。
    pub fn default_path() -> Option<PathBuf> {
        default_path_from_local_appdata(std::env::var_os("LOCALAPPDATA"))
    }

    /// 本服务使用的设置文件路径（绝对路径）。
    pub fn path(&self) -> &Path {
        &self.settings_path
    }

    /// 从磁盘加载设置并执行边界清洗。
    ///
    /// 永不失败：文件不存在（或不是普通文件）时返回 [`AppSettings::default`]；
    /// 读取失败、JSON 损坏或字段类型非法时，把原文件改名为 `<文件名>.bad-<唯一标识>`
    /// （绝不覆盖已有备份）并返回默认值。未知 JSON 字段被忽略，缺失字段使用默认值。
    /// 读取失败（IO 错误）时文件保持原样，详见 [`load_checked`](Self::load_checked)。
    pub fn load(&self) -> AppSettings {
        match self.load_checked() {
            SettingsLoad::Loaded(settings)
            | SettingsLoad::Discarded {
                defaults: settings, ..
            }
            | SettingsLoad::Unreadable {
                defaults: settings, ..
            } => settings,
        }
    }

    /// 与 [`load`](Self::load) 相同，但在读取失败时返回提示文本。
    pub fn load_with_notice(&self) -> (AppSettings, Option<String>) {
        match self.load_checked() {
            SettingsLoad::Loaded(settings) => (settings, None),
            SettingsLoad::Discarded { defaults, notice } => (defaults, Some(notice)),
            SettingsLoad::Unreadable { defaults, error } => (
                defaults,
                Some(format!(
                    "设置文件暂时无法读取（{error}），本次使用默认设置，原文件未被修改。"
                )),
            ),
        }
    }

    /// 读取设置并区分“确认损坏”与“暂时无法读取”。
    ///
    /// - [`SettingsLoad::Loaded`]：正常读取，或文件不存在（使用默认值）；
    /// - [`SettingsLoad::Discarded`]：JSON 无法解析，文件已改名为唯一的 `.bad-<标识>` 备份；
    /// - [`SettingsLoad::Unreadable`]：权限、共享冲突等 IO 错误。文件保持原样，
    ///   调用方应避免在本次会话中覆盖它（例如不注入设置存储）。
    pub fn load_checked(&self) -> SettingsLoad {
        match self.read_settings() {
            Ok(settings) => SettingsLoad::Loaded(settings),
            Err(error) if matches!(error, Error::Json(_)) => {
                let backup = self.move_to_bad_file();
                let notice = match backup {
                    Some(path) => format!(
                        "旧版设置读取失败（{error}），已把原文件改名为 {} 并使用新版默认设置。",
                        path.display()
                    ),
                    None => format!("旧版设置读取失败（{error}），已使用新版默认设置。"),
                };
                SettingsLoad::Discarded {
                    defaults: AppSettings::default(),
                    notice,
                }
            }
            Err(error) => SettingsLoad::Unreadable {
                defaults: AppSettings::default(),
                error: error.to_string(),
            },
        }
    }

    /// 将设置以 camelCase、2 空格缩进的 JSON 原子写入磁盘。
    ///
    /// 会创建缺失的父目录；先写入同目录临时文件 `.<文件名>.<标识>.tmp` 并落盘，再替换目标文件。
    /// 任一步骤失败（包括无法写入或改名）都会清理临时文件并返回错误。
    /// 本方法不会在写入前清洗传入的设置。
    pub fn save(&self, settings: &AppSettings) -> Result<()> {
        let directory = self
            .settings_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .ok_or_else(|| Error::Invalid("设置文件路径无效。".to_string()))?;
        let file_name = self
            .settings_path
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| Error::Invalid("设置文件路径无效。".to_string()))?;

        std::fs::create_dir_all(directory)?;

        let json = serde_json::to_string_pretty(settings)?;
        let (temp_path, mut file) = create_temp_file(directory, file_name)?;

        let write_result = file
            .write_all(json.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);

        let result = match write_result {
            Ok(()) => replace_with_retry(&temp_path, &self.settings_path).map_err(Error::from),
            Err(error) => Err(Error::from(error)),
        };

        // 改名成功后临时文件已不存在，失败时尽力清理。
        if let Err(error) = std::fs::remove_file(&temp_path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "FrameShelf: failed to remove temp settings file {}: {error}",
                temp_path.display()
            );
        }
        result
    }

    fn read_settings(&self) -> Result<AppSettings> {
        // 目录等非普通文件视为“不存在”。
        if !self.settings_path.is_file() {
            return Ok(AppSettings::default());
        }

        // 读取失败原样返回 IO 错误（只有解析失败才说明文件内容损坏）。
        let json = std::fs::read_to_string(&self.settings_path)?;
        let mut settings = parse_settings(&json)?;
        sanitize(&mut settings);
        Ok(settings)
    }

    /// 把损坏的设置文件改名为 `<settings.json>.bad-<唯一标识>`，返回备份路径。
    ///
    /// 名称唯一：绝不覆盖或删除已有的 `.bad` 备份。失败时返回 `None`，原文件保持原样。
    fn move_to_bad_file(&self) -> Option<PathBuf> {
        if !self.settings_path.is_file() {
            return None;
        }

        let file_name = self
            .settings_path
            .file_name()?
            .to_string_lossy()
            .into_owned();
        for _ in 0..16 {
            let mut bad_name = OsString::from(format!("{file_name}.bad-"));
            bad_name.push(temp_file_token());
            let bad_path = self.settings_path.with_file_name(bad_name);
            if bad_path.exists() {
                continue;
            }
            return std::fs::rename(&self.settings_path, &bad_path)
                .ok()
                .map(|()| bad_path);
        }
        None
    }
}

/// [`AppSettingsService::load_checked`] 的结果分类。
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsLoad {
    /// 正常读取（或文件不存在，使用默认值）。
    Loaded(AppSettings),
    /// 内容确认损坏（JSON 无法解析）：原文件已改名为唯一的 `.bad-<标识>` 备份，使用默认值。
    Discarded {
        defaults: AppSettings,
        notice: String,
    },
    /// 暂时无法读取（权限、共享冲突等 IO 错误）：文件保持原样，使用默认值。
    Unreadable {
        defaults: AppSettings,
        error: String,
    },
}

/// 解析设置 JSON。
///
/// 先解析为 [`serde_json::Value`]，把旧版 `System.Text.Json` 容忍的引用类型 `null`
/// 归一化后再反序列化为 [`AppSettings`]：
///
/// - `ratingNote: null` → `""`；
/// - `recentLibraries: null` → `[]`，数组中的 `null` 项跳过，条目 `path` / `name` 为
///   `null` 时分别按 `""` 处理（随后空 `path` 条目在清洗时被丢弃）；
/// - `dialogSizes: null` → `{}`，值为 `null` 的条目跳过。
///
/// 非可空值类型收到 `null`、顶层不是对象、字段类型错误或整体不是合法 JSON 时仍返回错误，
/// 由 [`AppSettingsService::load`] 走损坏文件路径。
fn parse_settings(json: &str) -> Result<AppSettings> {
    let mut object: Map<String, Value> = serde_json::from_str(json)?;
    normalize_legacy_nulls(&mut object);
    Ok(serde_json::from_value(Value::Object(object))?)
}

fn normalize_legacy_nulls(object: &mut Map<String, Value>) {
    if object.get("ratingNote").is_some_and(Value::is_null) {
        object.insert("ratingNote".to_string(), Value::String(String::new()));
    }

    if object.get("recentLibraries").is_some_and(Value::is_null) {
        object.insert("recentLibraries".to_string(), Value::Array(Vec::new()));
    }

    if let Some(Value::Array(entries)) = object.get_mut("recentLibraries") {
        entries.retain(|entry| !entry.is_null());

        for entry in entries {
            let Some(entry) = entry.as_object_mut() else {
                continue;
            };

            if entry.get("path").is_some_and(Value::is_null) {
                entry.insert("path".to_string(), Value::String(String::new()));
            }

            if entry.get("name").is_some_and(Value::is_null) {
                entry.insert("name".to_string(), Value::String(String::new()));
            }
        }
    }

    if object.get("dialogSizes").is_some_and(Value::is_null) {
        object.insert("dialogSizes".to_string(), Value::Object(Map::new()));
    }

    if let Some(Value::Object(sizes)) = object.get_mut("dialogSizes") {
        sizes.retain(|_, size| !size.is_null());
    }
}

fn create_temp_file(directory: &Path, file_name: &OsStr) -> Result<(PathBuf, File)> {
    for _ in 0..16 {
        let token = temp_file_token();
        let mut temp_name = OsString::from(".");
        temp_name.push(file_name);
        temp_name.push(".");
        temp_name.push(token);
        temp_name.push(".tmp");
        let temp_path = directory.join(temp_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(Error::Io(error)),
        }
    }

    Err(Error::Other("无法创建设置临时文件。".to_string()))
}

/// 原子替换目标文件。目标被短暂占用（杀毒软件、索引服务、另一个保存）时重试几次，
/// 而不是立刻让整次保存失败。
fn replace_with_retry(temp_path: &Path, target: &Path) -> std::io::Result<()> {
    const ATTEMPTS: usize = 3;
    const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

    let mut last_error = None;
    for attempt in 1..=ATTEMPTS {
        match std::fs::rename(temp_path, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                if attempt < ATTEMPTS {
                    std::thread::sleep(RETRY_DELAY);
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| std::io::Error::other("无法替换设置文件")))
}

fn temp_file_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("{nanos:016x}{pid:08x}{counter:08x}")
}
