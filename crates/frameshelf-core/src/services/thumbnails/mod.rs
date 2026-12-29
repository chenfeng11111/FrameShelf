//! 缩略图生成与缓存服务。
//!
//! 本模块对应旧版 `Services/ThumbnailService.cs`（以及 `IThumbnailService.cs`）与
//! `Services/ThumbnailCache.cs`：
//!
//! - [`ThumbnailService`] 负责缓存命中判断、按优先级调用注入的 [`crate::traits::ThumbnailGenerator`]、
//!   生成临时文件后原子改名、限制同时生成的数量、播放占用延后与同记录并发请求合并；
//! - [`ThumbnailCache`] 负责访问时间（写入缩略图文件自身的最后访问时间）、目录大小内存跟踪、
//!   保护刚交给调用方的缩略图以及按最久未使用顺序把缓存清理到上限的 90%。
//!
//! 某条记录的缩略图保存为
//! `<资源库根>/.frameshelf/thumbnails/<id>.jpg`，当媒体文件在缩略图生成之后被修改
//! （超过 1 秒容差）时会重新生成。处理流程遵循旧版：先请求 Windows Shell，视频回退到
//! libmpv 截帧，图片回退到 Skia，第一个成功的生成器胜出。缓存通过优先删除最久未使用
//! 的缩略图，保持在配置的大小上限之内。
//!
//! 与旧版的差异仅在并发模型：旧版是异步 API，这里全部是同步阻塞 API；缓存命中后的访问
//! 时间更新与上限检查仍放到后台线程执行，不阻塞调用方。

mod cache;
mod gate;
mod in_flight;
mod lookup;
mod service;

#[cfg(test)]
mod tests;

pub use cache::ThumbnailCache;
pub use lookup::thumbnail_path;
pub use service::ThumbnailService;
