//! 业务服务：资源库、导入、整理、查重、缩略图、元数据索引与应用设置。
//!
//! 服务层只依赖 `models`、`rules`、`store` 与 `traits`，不依赖 UI 或具体平台 API。
//! 平台能力（回收站、缩略图生成、元数据读取、画面指纹）通过 `traits` 中的抽象注入。

pub mod covers;
pub mod duplicate_scan;
pub(crate) mod file_ops;
pub mod import;
pub mod library;
pub mod metadata;
pub mod metadata_indexer;
pub mod null;
pub mod organizer;
pub mod path_guard;
pub mod playback;
pub mod scanner;
pub mod settings;
pub mod thumbnails;
