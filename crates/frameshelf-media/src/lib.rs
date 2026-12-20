//! 多媒体依赖封装：libmpv、MediaInfo、skia 图片解码与 libmpv 截帧。
//!
//! 当前 Phase 2 提供业务服务移植所需的媒体能力实现：
//!
//! - [`MediaInfoReader`]：动态加载 `libmediainfo.dll` 读取媒体技术元数据；
//! - [`SkiaImageThumbnailGenerator`]：用 Skia 为图片生成 480 像素框内的 JPEG 缩略图；
//! - [`MpvThumbnailGenerator`]：用 libmpv 为视频截帧并缩放为 JPEG 缩略图；
//! - [`SkiaThumbnailFingerprinter`]：解码缩略图并计算与旧版一致的 dHash 指纹。
//!
//! 各实现均满足 `Send + Sync`，可在后台线程并发调用；阻塞调用由调用方放到后台线程执行。
//! 具体超时、取消与错误映射见各模块文档。
//!
//! Phase 4 补齐：
//! - [`mpv::MpvApi`] / [`mpv::MpvPlayer`]：libmpv 动态加载、基线选项、专用事件线程与属性观察；
//! - [`image::decode_animated_rgba`]：GIF/APNG 等动图逐帧合成（300 帧 / 256 MB / 长边 2048）；
//! - [`image::decode_image_rgba`]：静态图 EXIF 方向校正与线性缩放。

pub mod fingerprint;
pub mod image;
pub mod mediainfo;
pub mod mpv;
pub mod mpv_thumbnail;

pub use fingerprint::SkiaThumbnailFingerprinter;
pub use image::SkiaImageThumbnailGenerator;
pub use mediainfo::{MEDIAINFO_DLL_ENV, MediaInfoReader};
pub use mpv_thumbnail::MpvThumbnailGenerator;
