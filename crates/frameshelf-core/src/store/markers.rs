//! 视频进度标记的增删改查。

use rusqlite::{Connection, params};

use crate::error::Error;
use crate::error::Result;
use crate::models::MediaMarker;
use crate::store::util::format_utc_now;

pub(crate) fn get_markers(connection: &mut Connection, media_id: i64) -> Result<Vec<MediaMarker>> {
    let mut statement = connection.prepare(
        "SELECT id, media_id, position_ms, note, created_at
FROM media_markers
WHERE media_id = ?
ORDER BY position_ms, id;",
    )?;
    let markers = statement
        .query_map(params![media_id], |row| {
            Ok(MediaMarker {
                id: row.get(0)?,
                media_id: row.get(1)?,
                position_ms: row.get(2)?,
                note: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(markers)
}

pub(crate) fn add_marker(
    connection: &mut Connection,
    media_id: i64,
    position_ms: i64,
    note: Option<&str>,
) -> Result<MediaMarker> {
    if position_ms < 0 {
        return Err(Error::Invalid("标记位置不能为负数。".to_string()));
    }

    let normalized_note = MediaMarker::normalize_note(note);
    let created_at = format_utc_now();

    let id: i64 = connection.query_row(
        "INSERT INTO media_markers (media_id, position_ms, note, created_at)
VALUES (?, ?, ?, ?)
RETURNING id;",
        params![media_id, position_ms, &normalized_note, &created_at],
        |row| row.get(0),
    )?;

    Ok(MediaMarker {
        id,
        media_id,
        position_ms,
        note: normalized_note,
        created_at,
    })
}

pub(crate) fn update_marker_note(
    connection: &mut Connection,
    marker_id: i64,
    note: Option<&str>,
) -> Result<()> {
    let affected = connection.execute(
        "UPDATE media_markers SET note = ? WHERE id = ?;",
        params![MediaMarker::normalize_note(note), marker_id],
    )?;
    ensure_marker_affected(affected, marker_id)
}

pub(crate) fn remove_marker(connection: &mut Connection, marker_id: i64) -> Result<()> {
    let affected = connection.execute(
        "DELETE FROM media_markers WHERE id = ?;",
        params![marker_id],
    )?;
    ensure_marker_affected(affected, marker_id)
}

/// 单行更新/删除必须命中记录：影响行数为 0 说明标记已不存在，不能静默成功。
fn ensure_marker_affected(affected: usize, marker_id: i64) -> Result<()> {
    if affected == 0 {
        return Err(Error::NotFound(format!("标记不存在（id={marker_id}）。")));
    }
    Ok(())
}
