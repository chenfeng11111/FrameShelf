//! 媒体查询：筛选（文件夹 / 位置类型 / 评分 / 标签 / 搜索）、排序、随机洗牌与时长查询。

use std::collections::HashSet;
use std::io;

use rusqlite::types::{Type, Value};
use rusqlite::{Connection, Row, params_from_iter};

use crate::error::Error;
use crate::error::Result;
use crate::models::{
    MediaKind, MediaLocationKind, MediaQuery, MediaRecord, MediaSortField, SortDirection,
    TagMatchMode, VideoDurationEntry,
};
use crate::store::util::{
    MAX_PARAMETERS_PER_STATEMENT, escape_like, media_kind_from_db_int, media_kind_to_db_int,
};

pub(crate) const MEDIA_COLUMNS: &str = "id, location_kind, path, folder, file_name, kind, size_bytes, modified_at, imported_at, rating";

pub(crate) const METADATA_JOIN: &str =
    " LEFT JOIN media_metadata ON media_metadata.media_id = media.id";

struct Filter {
    clause: String,
    params: Vec<Value>,
}

/// 按 [`MediaQuery`] 查询媒体记录。
pub(crate) fn query_media(
    connection: &mut Connection,
    query: &MediaQuery,
) -> Result<Vec<MediaRecord>> {
    let mut filter = build_filter(query);

    let sql = if query.sort_field == MediaSortField::Random {
        format!(
            "SELECT {MEDIA_COLUMNS} FROM media {} ORDER BY media.id ASC;",
            filter.clause
        )
    } else {
        let sort_column = sort_column(query.sort_field);
        let direction = match query.sort_direction {
            SortDirection::Descending => "DESC",
            SortDirection::Ascending => "ASC",
        };
        let join = if query.sort_field == MediaSortField::Duration {
            METADATA_JOIN
        } else {
            ""
        };
        let pagination = if query.limit.is_some() || query.offset > 0 {
            if let Some(limit) = query.limit {
                filter
                    .params
                    .push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
            } else {
                filter.params.push(Value::Integer(-1));
            }
            filter.params.push(Value::Integer(
                i64::try_from(query.offset).unwrap_or(i64::MAX),
            ));
            " LIMIT ? OFFSET ?"
        } else {
            ""
        };
        format!(
            "SELECT {MEDIA_COLUMNS} FROM media{join} {} ORDER BY {sort_column} {direction}, file_name ASC, id ASC{pagination};",
            filter.clause
        )
    };

    let mut statement = connection.prepare(&sql)?;
    let records = statement
        .query_map(params_from_iter(filter.params.iter()), read_media_record)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    drop(statement);

    if query.sort_field == MediaSortField::Random {
        let mut records = records;
        shuffle(&mut records, query.random_seed);
        let start = query.offset.min(records.len());
        let end = match query.limit {
            Some(limit) => start.saturating_add(limit).min(records.len()),
            None => records.len(),
        };
        return Ok(records[start..end].to_vec());
    }

    Ok(records)
}

/// 统计符合 [`MediaQuery`] 的记录数。
pub(crate) fn count_media(connection: &mut Connection, query: &MediaQuery) -> Result<usize> {
    let filter = build_filter(query);
    let sql = format!("SELECT COUNT(*) FROM media {};", filter.clause);
    let count: i64 = connection.query_row(&sql, params_from_iter(filter.params.iter()), |row| {
        row.get(0)
    })?;
    Ok(count.max(0) as usize)
}

/// 返回 scope 中 `id > after_id` 且尚无元数据行的视频，最多 `limit` 条。
pub(crate) fn query_videos_without_metadata(
    connection: &mut Connection,
    scope: &MediaQuery,
    after_id: i64,
    limit: i64,
) -> Result<Vec<MediaRecord>> {
    if limit <= 0 {
        return Err(Error::Invalid(format!(
            "limit 必须大于 0，实际为 {limit}。"
        )));
    }

    let mut filter = build_filter(scope);
    filter
        .params
        .push(Value::Integer(media_kind_to_db_int(MediaKind::Video)));
    filter.params.push(Value::Integer(after_id));
    filter.params.push(Value::Integer(limit));

    let condition = if filter.clause.is_empty() {
        "WHERE ".to_string()
    } else {
        format!("{} AND ", filter.clause)
    };

    let sql = format!(
        "SELECT {MEDIA_COLUMNS} FROM media{METADATA_JOIN} {condition}\
media.kind = ? AND media_metadata.media_id IS NULL AND media.id > ? \
ORDER BY media.id ASC LIMIT ?;"
    );

    let mut statement = connection.prepare(&sql)?;
    let records = statement
        .query_map(params_from_iter(filter.params.iter()), read_media_record)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(records)
}

/// 统计 scope 中尚无元数据行的视频数量。
pub(crate) fn count_videos_without_metadata(
    connection: &mut Connection,
    scope: &MediaQuery,
) -> Result<usize> {
    let mut filter = build_filter(scope);
    filter
        .params
        .push(Value::Integer(media_kind_to_db_int(MediaKind::Video)));

    let condition = if filter.clause.is_empty() {
        "WHERE ".to_string()
    } else {
        format!("{} AND ", filter.clause)
    };

    let sql = format!(
        "SELECT COUNT(*) FROM media{METADATA_JOIN} {condition}\
media.kind = ? AND media_metadata.media_id IS NULL;"
    );
    let count: i64 = connection.query_row(&sql, params_from_iter(filter.params.iter()), |row| {
        row.get(0)
    })?;
    Ok(count.max(0) as usize)
}

/// 返回 scope 中每个视频及其已存时长与分辨率，按时长、文件名排序。
pub(crate) fn query_video_durations(
    connection: &mut Connection,
    scope: &MediaQuery,
) -> Result<Vec<VideoDurationEntry>> {
    let mut filter = build_filter(scope);
    filter
        .params
        .push(Value::Integer(media_kind_to_db_int(MediaKind::Video)));

    let condition = if filter.clause.is_empty() {
        "WHERE ".to_string()
    } else {
        format!("{} AND ", filter.clause)
    };

    let sql = format!(
        "SELECT {MEDIA_COLUMNS}, \
COALESCE(media_metadata.duration_ms, 0), media_metadata.width, media_metadata.height \
FROM media{METADATA_JOIN} {condition}media.kind = ? \
ORDER BY COALESCE(media_metadata.duration_ms, 0) ASC, media.file_name COLLATE NOCASE ASC;"
    );

    let mut statement = connection.prepare(&sql)?;
    let entries = statement
        .query_map(params_from_iter(filter.params.iter()), |row| {
            let record = read_media_record(row)?;
            let duration_ms: i64 = row.get(10)?;
            let width: Option<i32> = row.get(11)?;
            let height: Option<i32> = row.get(12)?;
            Ok(VideoDurationEntry {
                record,
                duration_ms,
                width,
                height,
                visual_hash: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(entries)
}

fn sort_column(field: MediaSortField) -> &'static str {
    match field {
        MediaSortField::FileName => "file_name",
        MediaSortField::Size => "size_bytes",
        // 只有视频的时长才有意义：即使图片的元数据行带有持续时间，也算作零；
        // 元数据缺失或不含时长的视频同样算作零。
        MediaSortField::Duration => {
            "CASE WHEN kind = 0 THEN 0 ELSE COALESCE(media_metadata.duration_ms, 0) END"
        }
        MediaSortField::LastWriteTime => "modified_at",
        MediaSortField::Rating => "rating",
        MediaSortField::ImportedAt => "imported_at",
        MediaSortField::Random => "id",
    }
}

fn build_filter(query: &MediaQuery) -> Filter {
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if let Some(location_kind) = query.location_kind {
        clauses.push("location_kind = ?".to_string());
        params.push(Value::Integer(location_kind.as_db_int()));

        if let Some(folder) = &query.folder {
            params.push(Value::Text(folder.clone()));

            if query.include_subfolders {
                // 空文件夹表示资源库根目录：所有已存储的文件夹都是它的子孙。
                let prefix = if folder.is_empty() {
                    "%".to_string()
                } else {
                    format!("{}%", escape_like(&format!("{folder}\\")))
                };
                clauses.push("(folder = ? OR folder LIKE ? ESCAPE '\\')".to_string());
                params.push(Value::Text(prefix));
            } else {
                clauses.push("folder = ?".to_string());
            }
        }
    }

    if query.unrated_only {
        clauses.push("rating = 0".to_string());
    }

    if let Some(min_rating) = query.min_rating {
        clauses.push("rating >= ?".to_string());
        params.push(Value::Integer(i64::from(min_rating)));
    }

    let mut seen = HashSet::new();
    let tag_ids: Vec<i64> = query
        .tag_ids
        .iter()
        .copied()
        .filter(|id| seen.insert(*id))
        .collect();

    if !tag_ids.is_empty() {
        let mut groups = Vec::new();
        for chunk in tag_ids.chunks(MAX_PARAMETERS_PER_STATEMENT) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            groups.push(format!("({placeholders})"));
            params.extend(chunk.iter().map(|&id| Value::Integer(id)));
        }
        let tag_filter = groups.join(" OR tag_id IN ");

        if query.tag_match == TagMatchMode::All {
            clauses.push(format!(
                "id IN (SELECT media_id FROM media_tags \
WHERE tag_id IN {tag_filter} GROUP BY media_id \
HAVING COUNT(DISTINCT tag_id) = ?)"
            ));
            params.push(Value::Integer(tag_ids.len() as i64));
        } else {
            clauses.push(format!(
                "id IN (SELECT media_id FROM media_tags WHERE tag_id IN {tag_filter})"
            ));
        }
    }

    if let Some(search_text) = &query.search_text
        && !search_text.is_empty()
    {
        clauses.push("file_name LIKE ? ESCAPE '\\'".to_string());
        params.push(Value::Text(format!("%{}%", escape_like(search_text))));
    }

    let clause = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };

    Filter { clause, params }
}

pub(crate) fn read_media_record(row: &Row<'_>) -> rusqlite::Result<MediaRecord> {
    let location_kind_int: i64 = row.get(1)?;
    let location_kind = MediaLocationKind::from_db_int(location_kind_int)
        .map_err(|message| conversion_error(1, message))?;
    let kind_int: i64 = row.get(5)?;
    let kind = media_kind_from_db_int(kind_int).map_err(|message| conversion_error(5, message))?;

    Ok(MediaRecord {
        id: row.get(0)?,
        location_kind,
        stored_path: row.get(2)?,
        folder: row.get(3)?,
        file_name: row.get(4)?,
        kind,
        size_bytes: row.get(6)?,
        last_write_time: row.get(7)?,
        imported_at: row.get(8)?,
        rating: row.get(9)?,
    })
}

fn conversion_error(column: usize, message: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        Type::Integer,
        Box::new(io::Error::new(io::ErrorKind::InvalidData, message)),
    )
}

/// 用与 .NET `System.Random(seed)` 兼容的算法做 Fisher–Yates 原地洗牌。
fn shuffle(records: &mut [MediaRecord], seed: i32) {
    let mut random = DotNetRandom::new(seed);

    for index in (1..records.len()).rev() {
        let other = random.next(index + 1);
        records.swap(index, other);
    }
}

/// .NET `System.Random` 的带种子兼容实现（Knuth 减法生成器），保证同一种子得到同一顺序。
struct DotNetRandom {
    seed_array: [i32; 56],
    inext: usize,
    inextp: usize,
}

impl DotNetRandom {
    const MBIG: i32 = 2_147_483_647;
    const MSEED: i32 = 161_803_398;

    fn new(seed: i32) -> Self {
        let subtraction = if seed == i32::MIN {
            i32::MAX
        } else {
            seed.abs()
        };
        let mut seed_array = [0_i32; 56];
        // .NET 的构造函数在 unchecked 上下文里运算，极端种子下会回绕；这里用 wrapping 运算保持一致，
        // 否则 debug 构建会在 i32::MAX / i32::MIN 这类种子上 panic。
        let mut mj = Self::MSEED.wrapping_sub(subtraction);
        seed_array[55] = mj;
        let mut mk = 1_i32;

        for i in 1..55 {
            let ii = (21 * i) % 55;
            seed_array[ii] = mk;
            mk = mj.wrapping_sub(mk);
            if mk < 0 {
                mk = mk.wrapping_add(Self::MBIG);
            }
            mj = seed_array[ii];
        }

        for _ in 1..5 {
            for i in 1..56 {
                seed_array[i] = seed_array[i].wrapping_sub(seed_array[1 + (i + 30) % 55]);
                if seed_array[i] < 0 {
                    seed_array[i] = seed_array[i].wrapping_add(Self::MBIG);
                }
            }
        }

        Self {
            seed_array,
            inext: 0,
            inextp: 21,
        }
    }

    fn internal_sample(&mut self) -> i32 {
        let mut loc_inext = self.inext;
        let mut loc_inextp = self.inextp;

        loc_inext += 1;
        if loc_inext >= 56 {
            loc_inext = 1;
        }
        loc_inextp += 1;
        if loc_inextp >= 56 {
            loc_inextp = 1;
        }

        let mut result = self.seed_array[loc_inext].wrapping_sub(self.seed_array[loc_inextp]);
        if result == Self::MBIG {
            result -= 1;
        }
        if result < 0 {
            result = result.wrapping_add(Self::MBIG);
        }
        self.seed_array[loc_inext] = result;
        self.inext = loc_inext;
        self.inextp = loc_inextp;

        result
    }

    fn sample(&mut self) -> f64 {
        f64::from(self.internal_sample()) * (1.0 / f64::from(Self::MBIG))
    }

    fn next(&mut self, max_value: usize) -> usize {
        (self.sample() * max_value as f64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::DotNetRandom;

    #[test]
    fn dotnet_random_matches_legacy_knuth_sequence_shape() {
        let mut random = DotNetRandom::new(7);
        for max in 1..=40 {
            let value = random.next(max);
            assert!(value < max);
        }
        let mut a = DotNetRandom::new(7);
        let mut b = DotNetRandom::new(7);
        let first: Vec<usize> = (0..10).map(|_| a.next(100)).collect();
        let second: Vec<usize> = (0..10).map(|_| b.next(100)).collect();
        assert_eq!(first, second);
    }

    #[test]
    fn dotnet_random_matches_system_random_reference_sequences() {
        // 期望值取自 .NET 10 的 `new Random(seed).Next(100)` 前 10 个输出，
        // 覆盖普通种子与会让构造函数中间值回绕的极端种子。
        let cases: [(i32, [usize; 10]); 6] = [
            (7, [38, 87, 66, 5, 36, 67, 4, 95, 84, 85]),
            (0, [72, 81, 76, 55, 20, 55, 90, 44, 97, 27]),
            (-1, [24, 11, 46, 77, 65, 43, 35, 94, 10, 64]),
            (123_456_789, [50, 17, 62, 40, 91, 68, 8, 90, 55, 72]),
            (i32::MAX, [72, 81, 76, 55, 20, 55, 90, 44, 97, 27]),
            (i32::MIN, [72, 81, 76, 55, 20, 55, 90, 44, 97, 27]),
        ];

        for (seed, expected) in cases {
            let mut random = DotNetRandom::new(seed);
            let actual: Vec<usize> = (0..10).map(|_| random.next(100)).collect();
            assert_eq!(actual, expected.to_vec(), "seed {seed}");
        }
    }
}
