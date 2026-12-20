//! FrameShelf 核心领域层：模型、纯规则、SQLite 存储与业务服务。
//!
//! 本 crate 不依赖 Rune、UI 框架或具体平台 API；平台能力通过 [`traits`] 中的抽象注入。

pub mod cancel;
pub mod error;
pub mod version;

pub mod models;
pub mod rules;
pub mod services;
pub mod store;
pub mod traits;

pub use cancel::CancelToken;
pub use error::{Error, Result};
