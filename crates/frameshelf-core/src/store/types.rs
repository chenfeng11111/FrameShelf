//! 存储层专用的结果类型别名（不修改 `models/`）。

use std::collections::HashMap;

use crate::models::Tag;

/// 每个媒体项的标签，以媒体 id 为键（对应旧版 `Dictionary<long, IReadOnlyList<Tag>>`）。
pub type MediaTagMap = HashMap<i64, Vec<Tag>>;
