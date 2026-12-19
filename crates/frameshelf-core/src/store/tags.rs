//! 标签、标签分组与媒体—标签关联。

use rusqlite::{Connection, params, params_from_iter};

use crate::error::Error;
use crate::error::Result;
use crate::models::{Tag, TagGroup};
use crate::store::types::MediaTagMap;
use crate::store::util::{
    MAX_PARAMETERS_PER_STATEMENT, is_constraint_violation, normalize_tag_group_name,
    normalize_tag_name,
};

pub(crate) fn get_tags(connection: &mut Connection) -> Result<Vec<Tag>> {
    let mut statement = connection.prepare(
        "SELECT t.id, t.name, COUNT(mt.media_id), t.group_id
FROM tags AS t
LEFT JOIN media_tags AS mt ON mt.tag_id = t.id
GROUP BY t.id, t.name, t.group_id
ORDER BY t.name;",
    )?;
    let rows = statement.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let name: String = row.get(1)?;
        let media_count: i64 = row.get(2)?;
        let group_id: Option<i64> = row.get(3)?;
        Ok(Tag {
            id,
            name,
            media_count: media_count as i32,
            group_id,
        })
    })?;
    let tags = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(tags)
}

pub(crate) fn create_tag(
    connection: &mut Connection,
    name: &str,
    group_id: Option<i64>,
) -> Result<Tag> {
    let normalized_name = normalize_tag_name(name)?;

    if let Some(group) = group_id {
        ensure_tag_group_exists(connection, group)?;
    }

    let existing: i64 = connection.query_row(
        "SELECT COUNT(*) FROM tags WHERE name = ?;",
        params![normalized_name],
        |row| row.get(0),
    )?;
    if existing > 0 {
        return Err(Error::Invalid(format!("标签“{normalized_name}”已存在。")));
    }

    let insert_result = connection.execute(
        "INSERT INTO tags (name, group_id) VALUES (?, ?);",
        params![normalized_name, group_id],
    );

    match insert_result {
        Ok(_) => {
            let id = connection.last_insert_rowid();
            Ok(Tag {
                id,
                name: normalized_name,
                media_count: 0,
                group_id,
            })
        }
        Err(error) if is_constraint_violation(&error) => {
            Err(Error::Invalid(format!("标签“{normalized_name}”已存在。")))
        }
        Err(error) => Err(Error::Sqlite(error)),
    }
}

pub(crate) fn rename_tag(connection: &mut Connection, tag_id: i64, name: &str) -> Result<()> {
    let normalized_name = normalize_tag_name(name)?;

    let existing: i64 = connection.query_row(
        "SELECT COUNT(*) FROM tags WHERE name = ? AND id <> ?;",
        params![normalized_name, tag_id],
        |row| row.get(0),
    )?;
    if existing > 0 {
        return Err(Error::Invalid(format!("标签“{normalized_name}”已存在。")));
    }

    let update_result = connection.execute(
        "UPDATE tags SET name = ? WHERE id = ?;",
        params![normalized_name, tag_id],
    );

    match update_result {
        Ok(_) => Ok(()),
        Err(error) if is_constraint_violation(&error) => {
            Err(Error::Invalid(format!("标签“{normalized_name}”已存在。")))
        }
        Err(error) => Err(Error::Sqlite(error)),
    }
}

pub(crate) fn delete_tag(connection: &mut Connection, tag_id: i64) -> Result<()> {
    connection.execute("DELETE FROM tags WHERE id = ?;", params![tag_id])?;
    Ok(())
}

pub(crate) fn get_tag_groups(connection: &mut Connection) -> Result<Vec<TagGroup>> {
    let mut statement = connection.prepare("SELECT id, name FROM tag_groups ORDER BY name;")?;
    let groups = statement
        .query_map([], |row| {
            Ok(TagGroup {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(groups)
}

pub(crate) fn create_tag_group(connection: &mut Connection, name: &str) -> Result<TagGroup> {
    let normalized_name = normalize_tag_group_name(name)?;

    let existing: i64 = connection.query_row(
        "SELECT COUNT(*) FROM tag_groups WHERE name = ?;",
        params![normalized_name],
        |row| row.get(0),
    )?;
    if existing > 0 {
        return Err(Error::Invalid(format!("分组“{normalized_name}”已存在。")));
    }

    let insert_result = connection.execute(
        "INSERT INTO tag_groups (name) VALUES (?);",
        params![normalized_name],
    );

    match insert_result {
        Ok(_) => Ok(TagGroup {
            id: connection.last_insert_rowid(),
            name: normalized_name,
        }),
        Err(error) if is_constraint_violation(&error) => {
            Err(Error::Invalid(format!("分组“{normalized_name}”已存在。")))
        }
        Err(error) => Err(Error::Sqlite(error)),
    }
}

pub(crate) fn rename_tag_group(
    connection: &mut Connection,
    group_id: i64,
    name: &str,
) -> Result<()> {
    let normalized_name = normalize_tag_group_name(name)?;

    let existing: i64 = connection.query_row(
        "SELECT COUNT(*) FROM tag_groups WHERE name = ? AND id <> ?;",
        params![normalized_name, group_id],
        |row| row.get(0),
    )?;
    if existing > 0 {
        return Err(Error::Invalid(format!("分组“{normalized_name}”已存在。")));
    }

    let update_result = connection.execute(
        "UPDATE tag_groups SET name = ? WHERE id = ?;",
        params![normalized_name, group_id],
    );

    match update_result {
        Ok(_) => Ok(()),
        Err(error) if is_constraint_violation(&error) => {
            Err(Error::Invalid(format!("分组“{normalized_name}”已存在。")))
        }
        Err(error) => Err(Error::Sqlite(error)),
    }
}

pub(crate) fn delete_tag_group(connection: &mut Connection, group_id: i64) -> Result<()> {
    let transaction = connection.transaction()?;

    // 该分组的标签会保留下来并变为未分组。外键也会达到同样的效果，但这里显式更新，
    // 这样结果就不依赖外键约束是否生效。
    transaction.execute(
        "UPDATE tags SET group_id = NULL WHERE group_id = ?;",
        params![group_id],
    )?;
    transaction.execute("DELETE FROM tag_groups WHERE id = ?;", params![group_id])?;
    transaction.commit()?;
    Ok(())
}

pub(crate) fn set_tag_group(
    connection: &mut Connection,
    tag_id: i64,
    group_id: Option<i64>,
) -> Result<()> {
    if let Some(group) = group_id {
        ensure_tag_group_exists(connection, group)?;
    }

    connection.execute(
        "UPDATE tags SET group_id = ? WHERE id = ?;",
        params![group_id, tag_id],
    )?;
    Ok(())
}

/// 当分组已不存在时返回错误，避免把标签挂到已缺失的分组上。
fn ensure_tag_group_exists(connection: &Connection, group_id: i64) -> Result<()> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM tag_groups WHERE id = ?;",
        params![group_id],
        |row| row.get(0),
    )?;

    if count == 0 {
        return Err(Error::Invalid("分组不存在。".to_string()));
    }

    Ok(())
}

pub(crate) fn get_all_media_tags(connection: &mut Connection) -> Result<MediaTagMap> {
    let mut statement = connection.prepare(
        "SELECT mt.media_id, t.id, t.name,
       (SELECT COUNT(*) FROM media_tags AS c WHERE c.tag_id = t.id),
       t.group_id
FROM media_tags AS mt
JOIN tags AS t ON t.id = mt.tag_id
ORDER BY t.name, t.id;",
    )?;

    let rows = statement.query_map([], |row| {
        let media_id: i64 = row.get(0)?;
        let media_count: i64 = row.get(3)?;
        let tag = Tag {
            id: row.get(1)?,
            name: row.get(2)?,
            media_count: media_count as i32,
            group_id: row.get(4)?,
        };
        Ok((media_id, tag))
    })?;

    let mut result: MediaTagMap = std::collections::HashMap::new();
    for row in rows {
        let (media_id, tag) = row?;
        result.entry(media_id).or_default().push(tag);
    }

    Ok(result)
}

pub(crate) fn add_tag_to_media(
    connection: &mut Connection,
    media_ids: &[i64],
    tag_id: i64,
) -> Result<()> {
    if media_ids.is_empty() {
        return Ok(());
    }

    let transaction = connection.transaction()?;
    for chunk in media_ids.chunks(MAX_PARAMETERS_PER_STATEMENT) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "INSERT OR IGNORE INTO media_tags (media_id, tag_id) \
SELECT id, ? FROM media WHERE id IN ({placeholders});"
        );
        let mut values = Vec::with_capacity(chunk.len() + 1);
        values.push(rusqlite::types::Value::Integer(tag_id));
        values.extend(chunk.iter().map(|&id| rusqlite::types::Value::Integer(id)));
        transaction.execute(&sql, params_from_iter(values.iter()))?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn remove_tag_from_media(
    connection: &mut Connection,
    media_ids: &[i64],
    tag_id: i64,
) -> Result<()> {
    if media_ids.is_empty() {
        return Ok(());
    }

    let transaction = connection.transaction()?;
    for chunk in media_ids.chunks(MAX_PARAMETERS_PER_STATEMENT) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql =
            format!("DELETE FROM media_tags WHERE tag_id = ? AND media_id IN ({placeholders});");
        let mut values = Vec::with_capacity(chunk.len() + 1);
        values.push(rusqlite::types::Value::Integer(tag_id));
        values.extend(chunk.iter().map(|&id| rusqlite::types::Value::Integer(id)));
        transaction.execute(&sql, params_from_iter(values.iter()))?;
    }
    transaction.commit()?;
    Ok(())
}
