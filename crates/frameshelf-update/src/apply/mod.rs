//! 更新助手（`--apply-update`）：等待旧进程退出、准备并切换安装目录、启动新版并在失败时回滚。
//!
//! 该模块不依赖 UI，可在进程启动早期独立运行。
//!
//! # 安全性约定
//!
//! - **目标目录不来自命令行。** 安装目录与暂存目录由主程序写入
//!   `%LOCALAPPDATA%\FrameShelf\updates\apply-request.json`，助手用一次性令牌核对后读取；
//!   任何本机进程都无法再让助手替换或删除任意可写目录。
//! - **载荷之外的内容一律保留。** 新目录先在安装目录旁完整准备
//!   （`FrameShelf.new-<时间戳>`：载荷副本 + 安装目录中载荷之外内容的副本），因此卸载程序、
//!   `sources/`、用户自建文件都不会被删除。
//! - **先准备、后切换。** 全部复制与校验完成后才做“安装目录 → 临时 `.old-<时间戳>`、
//!   新目录 → 安装目录”两次改名，再把旧版本目录移入安装目录内保存；每次改名与回滚都检查
//!   结果，失败时保留旧版本目录。
//! - **重启成功后不保留备份。** 新版本重启通过健康检查后立即删除旧版本目录；若删除失败
//!   或助手中断，启动清理也会在安装目录完整时补删。仅当备份包含未能合并进新版本的内容
//!   （链接、与载荷同名的旧文件等）时标记 `preserve=1`，这类备份永不自动清理。
//! - **中断可恢复。** 启动时若发现安装目录缺失而存在 `.old-*`，自动把旧版本改回原位。

mod args;
mod backup;
mod cleanup;
mod control;
mod fs_ops;
mod helper;
mod process;
mod recovery;
mod staging;
mod swap;
mod validate;
mod version;

#[cfg(test)]
mod tests;

pub use args::{ApplyArgs, ApplyMode, parse_apply_args};
pub use cleanup::{cleanup_stale_artifacts, recover_interrupted_install};
pub use control::{app_data_dir, append_log, generate_token, updates_root, write_apply_request};
pub use fs_ops::target_dir_writable;
pub use helper::{run_apply_update, run_apply_update_in};
pub use process::wait_for_process_exit;
pub use recovery::{parse_recovery_args, run_recovery_install};
pub use staging::prepare_replacement;
pub use swap::{swap_directory, switch_directories};

pub(crate) use control::apply_ready_path;
