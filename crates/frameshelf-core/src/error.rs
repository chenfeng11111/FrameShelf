//! 核心层统一错误类型。
//!
//! 各模块（存储、服务、规则）统一使用 [`Error`] 与 [`Result`]，便于上层按类型分支处理，
//! 也便于后续为局域网协议映射错误码。

use thiserror::Error;

/// 核心层操作的结果类型。
pub type Result<T> = std::result::Result<T, Error>;

/// 核心层的错误。
#[derive(Debug, Error)]
pub enum Error {
    /// 文件系统读写失败。
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON 解析或序列化失败。
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    /// SQLite 操作失败。
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// 输入不合法（名称、路径、参数等）。
    #[error("invalid input: {0}")]
    Invalid(String),
    /// 数据确认损坏（资源库清单/设置文件无法解析、数据库不是 SQLite 或已损坏）。
    ///
    /// 与 [`Error::Io`] / [`Error::Sqlite`] 区分开：只有确认损坏才允许进入备份并重建流程，
    /// 暂时性的读取失败、占用或磁盘错误必须原样返回。
    #[error("corrupt: {0}")]
    Corrupt(String),
    /// 目标不存在（资源库、媒体、标签等）。
    #[error("not found: {0}")]
    NotFound(String),
    /// 操作被取消。
    #[error("cancelled")]
    Cancelled,
    /// 当前版本不支持的格式或特性。
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// 其他错误。
    #[error("{0}")]
    Other(String),
}
