//! 业务服务：资源库、导入、整理、查重、缩略图、元数据索引与应用设置。
//!
//! 服务层只依赖 `models`、`rules`、`store` 与 `traits`，不依赖 UI 或具体平台 API。

pub mod library;
pub mod scanner;
pub mod settings;
