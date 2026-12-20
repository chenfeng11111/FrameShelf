//! 资源库级元信息（保存在 `library_info` 表中的键值项）。

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::rules::rating_note;

const RATING_NOTE_KEY: &str = "rating_note";

pub(crate) fn get_rating_note(connection: &mut Connection) -> Result<String> {
    let note: Option<String> = connection
        .query_row(
            "SELECT value FROM library_info WHERE key = ?;",
            params![RATING_NOTE_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(rating_note::normalize(note.as_deref()))
}

pub(crate) fn save_rating_note(connection: &mut Connection, note: &str) -> Result<()> {
    let normalized = rating_note::normalize(Some(note));
    connection.execute(
        "INSERT INTO library_info (key, value) VALUES (?, ?)
ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
        params![RATING_NOTE_KEY, normalized],
    )?;
    Ok(())
}
