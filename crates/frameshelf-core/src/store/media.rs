//! 媒体记录的写入、删除、移动/重命名、文件状态与评分更新。

use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};

use crate::error::Error;
use crate::error::Result;
use crate::models::MediaRecord;
use crate::store::util::{
    MAX_PARAMETERS_PER_STATEMENT, escape_like, format_utc_now, is_default_timestamp,
    media_kind_to_db_int,
};

pub(crate) fn add_media(
    connection: &mut Connection,
    records: &[MediaRecord],
) -> Result<Vec<MediaRecord>> {
    if records.is_empty() {
        return Ok(Vec::new());
    }

    let transaction = connection.transaction()?;
    let mut inserted = Vec::with_capacity(records.len());

    {
        let mut insert = transaction.prepare(
            "INSERT INTO media \
(location_kind, path, folder, file_name, kind, size_bytes, modified_at, imported_at, rating) \
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
ON CONFLICT(location_kind, path) DO NOTHING;",
        )?;
        let mut last_row_id = transaction.prepare("SELECT last_insert_rowid();")?;

        for record in records {
            let imported_at = if is_default_timestamp(&record.imported_at) {
                format_utc_now()
            } else {
                record.imported_at.clone()
            };

            let affected = insert.execute(params![
                record.location_kind.as_db_int(),
                &record.stored_path,
                &record.folder,
                &record.file_name,
                media_kind_to_db_int(record.kind),
                record.size_bytes,
                &record.last_write_time,
                &imported_at,
                record.rating,
            ])?;

            if affected == 0 {
                continue;
            }

            let id: i64 = last_row_id.query_row([], |row| row.get(0))?;
            inserted.push(MediaRecord {
                id,
                imported_at,
                ..record.clone()
            });
        }
    }

    transaction.commit()?;
    Ok(inserted)
}

pub(crate) fn remove_media(connection: &mut Connection, media_ids: &[i64]) -> Result<()> {
    if media_ids.is_empty() {
        return Ok(());
    }

    let transaction = connection.transaction()?;
    for chunk in media_ids.chunks(MAX_PARAMETERS_PER_STATEMENT) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql = format!("DELETE FROM media WHERE id IN ({placeholders});");
        transaction.execute(&sql, params_from_iter(chunk.iter()))?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn remove_media_in_folder(
    connection: &mut Connection,
    folder: &str,
) -> Result<Vec<i64>> {
    let prefix = format!("{}%", escape_like(&format!("{folder}\\")));
    let mut statement = connection.prepare(
        r"DELETE FROM media
WHERE location_kind = 0
  AND (folder = ? OR folder LIKE ? ESCAPE '\')
RETURNING id;",
    )?;
    let rows = statement.query_map(params![folder, prefix], |row| row.get::<_, i64>(0))?;
    let mut removed_ids = Vec::new();

    for row in rows {
        removed_ids.push(row?);
    }

    Ok(removed_ids)
}

pub(crate) fn update_file_state(
    connection: &mut Connection,
    media_id: i64,
    size_bytes: i64,
    last_write_time: &str,
) -> Result<()> {
    let affected = connection.execute(
        "UPDATE media SET size_bytes = ?, modified_at = ? WHERE id = ?;",
        params![size_bytes, last_write_time, media_id],
    )?;
    ensure_media_updated(affected, media_id)
}

pub(crate) fn move_media(
    connection: &mut Connection,
    media_id: i64,
    stored_path: &str,
    folder: &str,
) -> Result<()> {
    let affected = connection.execute(
        "UPDATE media SET path = ?, folder = ? WHERE id = ?;",
        params![stored_path, folder, media_id],
    )?;
    ensure_media_updated(affected, media_id)
}

pub(crate) fn rename_media(
    connection: &mut Connection,
    media_id: i64,
    stored_path: &str,
    file_name: &str,
) -> Result<()> {
    let affected = connection.execute(
        "UPDATE media SET path = ?, file_name = ? WHERE id = ?;",
        params![stored_path, file_name, media_id],
    )?;
    ensure_media_updated(affected, media_id)
}

/// 单行更新必须命中记录：影响行数为 0 说明目标 id 已不存在，不能静默成功。
fn ensure_media_updated(affected: usize, media_id: i64) -> Result<()> {
    if affected == 0 {
        return Err(Error::NotFound(format!(
            "媒体记录不存在（id={media_id}）。"
        )));
    }
    Ok(())
}

pub(crate) fn rename_folder(
    connection: &mut Connection,
    old_folder: &str,
    new_folder: &str,
) -> Result<usize> {
    if old_folder.trim().is_empty() {
        return Err(Error::Invalid("old_folder 不能为空。".to_string()));
    }
    if new_folder.trim().is_empty() {
        return Err(Error::Invalid("new_folder 不能为空。".to_string()));
    }

    let prefix = format!("{}%", escape_like(&format!("{old_folder}\\")));
    let updated = connection.execute(
        r"UPDATE media
SET path = ?1 || substr(path, length(?2) + 1),
    folder = ?1 || substr(folder, length(?2) + 1)
WHERE location_kind = 0
  AND (folder = ?2 OR folder LIKE ?3 ESCAPE '\');",
        params![new_folder, old_folder, prefix],
    )?;
    Ok(updated)
}

pub(crate) fn set_rating(
    connection: &mut Connection,
    media_ids: &[i64],
    rating: i32,
) -> Result<()> {
    if !(0..=5).contains(&rating) {
        return Err(Error::Invalid("评分必须在 0 到 5 之间。".to_string()));
    }

    if media_ids.is_empty() {
        return Ok(());
    }

    let transaction = connection.transaction()?;
    for chunk in media_ids.chunks(MAX_PARAMETERS_PER_STATEMENT) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql = format!("UPDATE media SET rating = ? WHERE id IN ({placeholders});");
        let mut values = Vec::with_capacity(chunk.len() + 1);
        values.push(Value::Integer(i64::from(rating)));
        values.extend(chunk.iter().map(|&id| Value::Integer(id)));
        transaction.execute(&sql, params_from_iter(values.iter()))?;
    }
    transaction.commit()?;
    Ok(())
}
