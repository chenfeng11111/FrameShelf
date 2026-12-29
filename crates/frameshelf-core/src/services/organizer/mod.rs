//! 资源库的文件夹级组织（对应旧版 `Services/LibraryOrganizer.cs` 与 `ILibraryOrganizer.cs`）。
//!
//! 文件夹就是资源库文件夹内的普通目录；移动、重命名、删除文件时既会改动磁盘上的文件，
//! 也会更新数据库记录。所有函数都是同步阻塞 API：取消通过 [`crate::cancel::CancelToken`]，进度通过回调报告，
//! 删除文件与文件夹通过 [`crate::traits::RecycleBin`] 抽象完成（Windows 上由平台 crate 送入回收站）。
//!
//! 错误映射（旧版异常 → [`crate::error::Error`]）：
//! - `ArgumentException` 与操作前的 `InvalidOperationException`（非法名称、路径越界、目标已存在、
//!   重命名外部引用等）→ [`crate::error::Error::Invalid`]；
//! - `DirectoryNotFoundException` / `FileNotFoundException` → [`crate::error::Error::NotFound`]；
//! - 包装了 IO / 数据库失败的 `InvalidOperationException`（例如“无法创建文件夹”“记录更新失败”等）
//!   → [`crate::error::Error::Other`]，消息保留旧版中文文案；
//! - `OperationCanceledException` → [`crate::error::Error::Cancelled`]。
//!
//! 旧版 `DeleteMediaFilesAsync` 只返回可移除的记录 id，由 `MainViewModel` 再调用
//! `RemoveMediaAsync` 删除记录；本模块按新接口要求在得到可移除 id 后直接通过存储删除这些记录
//! （文件无法删除的项不在其中，因此其记录保留），返回值仍保持 [`crate::models::MediaRemovalResult`] 结构。

mod delete;
mod delete_journal;
mod folder_rename;
mod folders;
mod media_move;
mod media_rename;
mod missing;
mod names;
mod shared;

#[cfg(test)]
mod tests;

pub use delete::{delete_folder, delete_media_files};
pub use delete_journal::recover_pending_deletes;
pub use folder_rename::{recover_pending_folder_renames, rename_folder};
pub use folders::{create_folder, get_folders};
pub use media_move::move_media;
pub use media_rename::{rename_media, rename_media_batch};
pub use missing::find_missing_media;
