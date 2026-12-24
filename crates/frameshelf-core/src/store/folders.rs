//! 文件夹统计、顶层文件夹手动顺序与排序模式。

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::models::{FolderEntry, FolderOrderState, FolderSortMode, MediaLocationKind};
use crate::store::util::folder_sort_mode_from_text;

const FOLDER_SORT_MODE_KEY: &str = "folder_sort_mode";
const MANUAL_FOLDER_SORT_VALUE: &str = "manual";
const NAME_FOLDER_SORT_VALUE: &str = "name";

pub(crate) fn get_folders(connection: &mut Connection) -> Result<Vec<FolderEntry>> {
    let mut statement = connection.prepare(
        "SELECT location_kind, folder, COUNT(*)
FROM media
GROUP BY location_kind, folder
ORDER BY location_kind, folder;",
    )?;
    let rows = statement.query_map([], |row| {
        let location_kind_int: i64 = row.get(0)?;
        let location_kind =
            MediaLocationKind::from_db_int(location_kind_int).map_err(|message| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Integer,
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        message,
                    )),
                )
            })?;
        let folder: String = row.get(1)?;
        let count: i64 = row.get(2)?;
        Ok(FolderEntry {
            location_kind,
            folder,
            count: count as i32,
        })
    })?;
    let folders = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(folders)
}

pub(crate) fn get_folder_order(connection: &mut Connection) -> Result<FolderOrderState> {
    let mode_text: Option<String> = connection
        .query_row(
            "SELECT value FROM library_info WHERE key = ?;",
            params![FOLDER_SORT_MODE_KEY],
            |row| row.get(0),
        )
        .optional()?;

    let mut statement =
        connection.prepare("SELECT folder FROM folder_order ORDER BY position, folder;")?;
    let folders = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(FolderOrderState {
        mode: folder_sort_mode_from_text(mode_text.as_deref()),
        folders,
    })
}

pub(crate) fn save_folder_order(
    connection: &mut Connection,
    state: &FolderOrderState,
) -> Result<()> {
    // 顺序是一份文件夹列表；重复存储同一个文件夹会违反主键约束。
    // `folder_order.folder` 使用 `COLLATE NOCASE`，只折叠 ASCII 字母；去重必须用同一规则，
    // 否则去重结果与唯一约束不一致：Unicode 折叠会把数据库视为不同的名称（如 "Ärger" 与 "ärger"）悄悄丢掉。
    let mut folders = Vec::new();
    let mut seen = HashSet::new();

    for folder in &state.folders {
        let trimmed = folder.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_uppercase()) {
            folders.push(trimmed.to_string());
        }
    }

    let transaction = connection.transaction()?;
    transaction.execute("DELETE FROM folder_order;", [])?;

    {
        let mut insert =
            transaction.prepare("INSERT INTO folder_order (folder, position) VALUES (?, ?);")?;
        for (index, folder) in folders.iter().enumerate() {
            insert.execute(params![folder, index as i64])?;
        }
    }

    let mode_value = match state.mode {
        FolderSortMode::Manual => MANUAL_FOLDER_SORT_VALUE,
        FolderSortMode::Name => NAME_FOLDER_SORT_VALUE,
    };
    transaction.execute(
        "INSERT INTO library_info (key, value) VALUES (?, ?)
ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
        params![FOLDER_SORT_MODE_KEY, mode_value],
    )?;
    transaction.commit()?;
    Ok(())
}
