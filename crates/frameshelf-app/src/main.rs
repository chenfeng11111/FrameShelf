//! FrameShelf application entry point and composition root.
//!
//! Wires real platform/media services into the Rune UI (`frameshelf-ui`),
//! parses the `--library` CLI flag, restores settings and opens the requested
//! or most recent library asynchronously.

// Use the Windows GUI subsystem so launching frameshelf.exe does not allocate a
// console window. Keep the console subsystem for test builds so test output stays
// visible.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod update_backend;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use frameshelf_core::models::AppSettings;
use frameshelf_core::rules::window_size;
use frameshelf_core::services::null::NullThumbnailGenerator;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_core::services::thumbnails::ThumbnailService;
use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailProvider};
use frameshelf_media::image::{decode_animated_rgba_with_cancel, decode_image_rgba_with_cancel};
use frameshelf_media::mpv::{MpvApi, MpvPlayer, PlayerEvent as MediaPlayerEvent, PlayerState};
use frameshelf_media::{
    MediaInfoReader, MpvThumbnailGenerator, SkiaImageThumbnailGenerator, SkiaThumbnailFingerprinter,
};
use frameshelf_platform_win::{
    ChildHostWindow, ShellThumbnailGenerator, WindowsNameComparer, WindowsRecycleBin,
    bring_to_front,
};
use frameshelf_ui::app_state::AppState;
use frameshelf_ui::services::{
    AnimatedBitmap, AppServices, ImageBitmapLoader, LibraryFactory, LibraryServices,
    OpenLibraryOutcome, PlaybackBackend, PlaybackController, PlayerEvent, PlayerSnapshot,
    ShellActions, ThumbnailBitmapLoader, WindowActivator,
};
use frameshelf_ui::thumbs::RgbaBitmap;
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use update_backend::AppUpdateBackend;

struct AppPlaybackBackend {
    api: Result<Arc<MpvApi>, String>,
}

struct AppShellActions;

impl ShellActions for AppShellActions {
    fn open_path(&self, path: &Path) -> Result<(), String> {
        frameshelf_platform_win::open_path(path).map_err(|error| error.to_string())
    }

    fn reveal_path(&self, path: &Path) -> Result<(), String> {
        frameshelf_platform_win::reveal_path(path).map_err(|error| error.to_string())
    }
}

struct AppMpvController {
    // Drop order: mpv core/child HWND must be released before the host slot.
    player: Mutex<Option<Arc<MpvPlayer>>>,
    host: Mutex<Option<ChildHostWindow>>,
}

impl AppMpvController {
    /// Clone the player handle under the lock, then call it without the lock:
    /// a screenshot in progress must not block the UI thread's `snapshot()` /
    /// `set_paused()` for seconds.
    fn with_player<T>(&self, f: impl FnOnce(&MpvPlayer) -> Result<T, String>) -> Result<T, String> {
        let player = {
            let guard = self
                .player
                .lock()
                .map_err(|_| "播放器句柄锁异常".to_string())?;
            guard.clone()
        };
        let Some(player) = player else {
            return Err("播放器已销毁".to_string());
        };
        f(player.as_ref())
    }

    fn take_player(&self) -> Option<Arc<MpvPlayer>> {
        self.player
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

impl PlaybackController for AppMpvController {
    fn load(&self, path: &Path) -> Result<(), String> {
        self.with_player(|player| player.loadfile(&path.to_string_lossy()))
    }

    fn stop(&self) -> Result<(), String> {
        self.with_player(|player| player.stop())
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.with_player(|player| player.set_paused(paused))
    }

    fn seek_exact(&self, seconds: f64) -> Result<(), String> {
        self.with_player(|player| player.seek_exact(seconds))
    }

    fn set_speed(&self, speed: f64) -> Result<(), String> {
        self.with_player(|player| player.set_speed(speed))
    }

    fn set_volume(&self, volume: i32) -> Result<(), String> {
        self.with_player(|player| player.set_volume(volume))
    }

    fn set_mute(&self, muted: bool) -> Result<(), String> {
        self.with_player(|player| player.set_mute(muted))
    }

    fn capture_frame(&self, destination: &Path) -> Result<(), String> {
        self.with_player(|player| player.screenshot_to_file(destination))
    }

    fn snapshot(&self) -> PlayerSnapshot {
        let state = self
            .with_player(|player| Ok(player.snapshot()))
            .unwrap_or_else(|_| PlayerState::default());
        PlayerSnapshot {
            time_pos: state.time_pos,
            duration: state.duration,
            paused: state.paused,
            eof_reached: state.eof_reached,
            core_idle: state.core_idle,
            paused_for_cache: state.paused_for_cache,
            loaded: state.loaded,
            error: state.error,
        }
    }

    fn take_events(&self) -> Vec<PlayerEvent> {
        let events = self
            .with_player(|player| Ok(player.take_events()))
            .unwrap_or_default();
        events
            .into_iter()
            .map(|event| match event {
                // Stale events of a superseded load were already filtered out by
                // `MpvPlayer::take_events`.
                MediaPlayerEvent::FileLoaded { .. } => PlayerEvent::FileLoaded,
                MediaPlayerEvent::EndFile {
                    reason, eof, error, ..
                } => PlayerEvent::EndFile { reason, eof, error },
                MediaPlayerEvent::Shutdown => PlayerEvent::Shutdown,
            })
            .collect()
    }

    fn destroy(&self) {
        // Destroy mpv (blocking terminate_destroy) first, then the child HWND.
        if let Some(player) = self.take_player() {
            player.destroy();
            drop(player);
        }
        self.host
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }

    fn destroy_in_background(&self, after: Box<dyn FnOnce() + Send + 'static>) {
        let Some(player) = self.take_player() else {
            after();
            return;
        };

        // `terminate_destroy` can block for seconds; keep it off the UI thread.
        // The child HWND stays alive until `after` posts the controller's drop
        // back to the UI thread. The slots let the calling thread finish the
        // work itself when the background thread cannot be started.
        let player_slot = Arc::new(Mutex::new(Some(player)));
        let after_slot = Arc::new(Mutex::new(Some(after)));
        let thread_player = Arc::clone(&player_slot);
        let thread_after = Arc::clone(&after_slot);

        let spawned = std::thread::Builder::new()
            .name("frameshelf-mpv-destroy".to_string())
            .spawn(move || {
                let player = thread_player
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                if let Some(player) = player {
                    player.destroy();
                    drop(player);
                }
                let after = thread_after
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                if let Some(after) = after {
                    after();
                }
            });

        if let Err(error) = spawned {
            eprintln!("FrameShelf: failed to spawn mpv destroy thread: {error}");
            let player = player_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(player) = player {
                player.destroy();
                drop(player);
            }
            let after = after_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(after) = after {
                after();
            }
        }
    }
}

impl Drop for AppMpvController {
    fn drop(&mut self) {
        self.destroy();
    }
}

impl PlaybackBackend for AppPlaybackBackend {
    fn create_player(
        &self,
        native_view: &rune::NativeView,
    ) -> Result<Arc<dyn PlaybackController>, String> {
        let api = self.api.as_ref().map_err(|e| e.clone())?;
        if !native_view.in_window() {
            return Err("pending: NativeView container not attached".to_string());
        }
        let handle = native_view
            .window_handle()
            .map_err(|error| format!("pending: NativeView handle unavailable: {error}"))?;
        let parent = match handle.as_raw() {
            RawWindowHandle::Win32(win32) => win32.hwnd.get(),
            _ => return Err("不支持的原生窗口类型".to_string()),
        };
        let host = ChildHostWindow::new(parent)?;
        let player = MpvPlayer::new(api.clone(), host.hwnd())?;
        Ok(Arc::new(AppMpvController {
            player: Mutex::new(Some(Arc::new(player))),
            host: Mutex::new(Some(host)),
        }))
    }
}

struct AppWindowActivator {
    hwnd: Arc<Mutex<Option<isize>>>,
}

impl WindowActivator for AppWindowActivator {
    fn bring_to_front(&self) {
        if let Ok(guard) = self.hwnd.lock()
            && let Some(hwnd) = *guard
        {
            bring_to_front(hwnd);
        }
    }
}

struct AppThumbnailLoader;

impl ThumbnailBitmapLoader for AppThumbnailLoader {
    fn load_thumbnail(
        &self,
        thumbnail_path: &Path,
        cancel: &frameshelf_core::cancel::CancelToken,
    ) -> Option<RgbaBitmap> {
        decode_image_rgba_with_cancel(thumbnail_path, 960, cancel).map(|image| RgbaBitmap {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        })
    }
}

struct AppImageLoader;

impl ImageBitmapLoader for AppImageLoader {
    fn load_image(
        &self,
        path: &Path,
        max_long_side: u32,
        cancel: &frameshelf_core::cancel::CancelToken,
    ) -> Option<RgbaBitmap> {
        decode_image_rgba_with_cancel(path, max_long_side, cancel).map(|image| RgbaBitmap {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        })
    }

    fn load_animation(
        &self,
        path: &Path,
        max_long_side: u32,
        cancel: &frameshelf_core::cancel::CancelToken,
    ) -> Option<AnimatedBitmap> {
        let animation = decode_animated_rgba_with_cancel(path, max_long_side, cancel)?;
        if animation.frames.len() <= 1 {
            return None;
        }
        Some(AnimatedBitmap {
            width: animation.width,
            height: animation.height,
            frames: animation
                .frames
                .into_iter()
                .map(|frame| RgbaBitmap {
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                })
                .collect(),
            durations_ms: animation.durations_ms,
            play_count: animation.play_count,
            cycle_ms: animation.cycle_ms,
        })
    }
}

struct AppLibraryFactory {
    mpv_api: Option<Arc<MpvApi>>,
}

impl AppLibraryFactory {
    fn build_services(
        &self,
        library: frameshelf_core::models::Library,
        store: Arc<dyn frameshelf_core::traits::LibraryBackend>,
        settings: &AppSettings,
    ) -> Arc<LibraryServices> {
        let playback = Arc::new(MediaPlaybackCoordinator::new());
        let shell = Arc::new(ShellThumbnailGenerator::new());
        let video: Arc<dyn ThumbnailGenerator> = match &self.mpv_api {
            Some(api) => Arc::new(MpvThumbnailGenerator::new(Arc::clone(api))),
            None => Arc::new(NullThumbnailGenerator),
        };
        let image = Arc::new(SkiaImageThumbnailGenerator::new());
        let thumbnail_service = Arc::new(ThumbnailService::new_with_kind_generators(
            shell,
            video,
            image,
            playback.clone(),
            settings.thumbnail_cache_limit_bytes,
        ));
        let thumbnails: Arc<dyn ThumbnailProvider> = thumbnail_service.clone();
        let metadata_reader_result = MediaInfoReader::load_default();
        let metadata_reader_error = metadata_reader_result
            .as_ref()
            .err()
            .map(|error| error.to_string());
        let metadata_reader = match metadata_reader_result {
            Ok(reader) => {
                Some(Arc::new(reader) as Arc<dyn frameshelf_core::traits::MetadataReader>)
            }
            Err(_) => None,
        };
        let fingerprinter: Arc<dyn frameshelf_core::traits::ThumbnailFingerprinter> =
            Arc::new(SkiaThumbnailFingerprinter::new());
        let recycle_bin: Arc<dyn frameshelf_core::traits::RecycleBin> =
            Arc::new(WindowsRecycleBin::new());
        Arc::new(LibraryServices {
            library,
            backend: store,
            thumbnails: Some(thumbnails),
            metadata_reader,
            metadata_reader_error,
            fingerprinter: Some(fingerprinter),
            recycle_bin: Some(recycle_bin),
            thumbnail_loader: Some(Arc::new(AppThumbnailLoader)),
            image_loader: Some(Arc::new(AppImageLoader)),
            playback,
            name_comparer: Arc::new(WindowsNameComparer),
        })
    }

    fn ready(
        &self,
        library: frameshelf_core::models::Library,
        store: Arc<dyn frameshelf_core::traits::LibraryBackend>,
        settings: &AppSettings,
        notice: Option<String>,
    ) -> OpenLibraryOutcome {
        OpenLibraryOutcome::Ready {
            services: self.build_services(library, store, settings),
            notice,
        }
    }
}

impl LibraryFactory for AppLibraryFactory {
    fn open_or_create(
        &self,
        root_path: &str,
        name: Option<&str>,
        settings: &AppSettings,
    ) -> Result<OpenLibraryOutcome, String> {
        match name {
            Some(name) => {
                let library = frameshelf_core::services::library::create(root_path, name)
                    .map_err(|error| error.to_string())?;
                let store = frameshelf_core::services::library::open_store(&library)
                    .map_err(|error| error.to_string())?;
                Ok(self.ready(library, store, settings, None))
            }
            None => {
                // 只有确认损坏才返回 Corrupt（磁盘数据未被改动），其余错误原样返回。
                match frameshelf_core::services::library::open_checked(root_path)
                    .map_err(|error| error.to_string())?
                {
                    frameshelf_core::services::library::OpenOutcome::Opened(opened) => {
                        Ok(self.ready(opened.library, opened.store, settings, opened.read_failure))
                    }
                    frameshelf_core::services::library::OpenOutcome::Corrupt {
                        reason,
                        root_path,
                    } => Ok(OpenLibraryOutcome::Corrupt { root_path, reason }),
                }
            }
        }
    }

    fn recreate_corrupt(
        &self,
        root_path: &str,
        settings: &AppSettings,
    ) -> Result<OpenLibraryOutcome, String> {
        let opened = frameshelf_core::services::library::recreate_after_corruption(root_path)
            .map_err(|error| error.to_string())?;
        Ok(self.ready(opened.library, opened.store, settings, opened.read_failure))
    }
}

fn parse_library_arg(args: &[String]) -> Option<String> {
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg.eq_ignore_ascii_case("--library") {
            return args.get(index + 1).cloned();
        }
        if let Some((flag, value)) = arg.split_once('=')
            && flag.eq_ignore_ascii_case("--library")
        {
            return Some(value.to_string());
        }
        index += 1;
    }
    None
}

fn on_placement(
    state: &mut AppState,
    placement: rune::WindowPlacement,
    _tx: &mut rune::Tx,
) -> bool {
    state.apply_window_placement(placement);
    false
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg.eq_ignore_ascii_case(flag) {
            return args.get(index + 1).cloned();
        }
        if let Some((name, value)) = arg.split_once('=')
            && name.eq_ignore_ascii_case(flag)
        {
            return Some(value.to_string());
        }
        index += 1;
    }
    None
}

/// Install a panic hook that appends diagnostics to `%LOCALAPPDATA%\FrameShelf\logs\panic.log`.
///
/// The app uses the Windows GUI subsystem, where stderr is invisible; without a log file a
/// panic in a background thread (or during startup) leaves no trace for troubleshooting.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
            (*text).to_string()
        } else if let Some(text) = info.payload().downcast_ref::<String>() {
            text.clone()
        } else {
            "unknown panic payload".to_string()
        };
        let location = info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_else(|| "unknown location".to_string());
        let message = format!(
            "[{}] panic at {location}: {payload}\n{}\n",
            frameshelf_core::services::library::format_utc_now(),
            std::backtrace::Backtrace::force_capture()
        );
        if let Some(directory) = panic_log_directory() {
            let _ = std::fs::create_dir_all(&directory);
            if let Ok(mut file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join("panic.log"))
            {
                let _ = file.write_all(message.as_bytes());
                let _ = file.flush();
            }
        }
        eprintln!("{message}");
        default_hook(info);
    }));
}

fn panic_log_directory() -> Option<std::path::PathBuf> {
    if let Some(base) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
        return Some(
            std::path::PathBuf::from(base)
                .join("FrameShelf")
                .join("logs"),
        );
    }
    None
}

fn run_auto_update(
    manifest_override: Option<String>,
    restart_args: &[String],
) -> Result<(), String> {
    let config = frameshelf_update::UpdateConfig::from_environment(manifest_override);
    let current = frameshelf_update::current_version();
    println!(
        "[update] current={} manifest={}",
        current, config.manifest_source
    );
    match frameshelf_update::check_for_update(&config, current)? {
        frameshelf_update::CheckOutcome::UpToDate { latest } => {
            println!("[update] up-to-date latest={latest}");
            Ok(())
        }
        frameshelf_update::CheckOutcome::Available(info) => {
            println!(
                "[update] available version={} size={} urls={}",
                info.version,
                info.size,
                info.urls.len()
            );
            let cancel = AtomicBool::new(false);
            let last_printed = Mutex::new(0u64);
            let staged = frameshelf_update::download_and_stage(
                &info,
                &frameshelf_update::apply::updates_root(),
                &|downloaded, total| {
                    let percent = downloaded
                        .saturating_mul(100)
                        .checked_div(total)
                        .unwrap_or(0);
                    if let Ok(mut guard) = last_printed.lock()
                        && (*guard != percent || percent == 100)
                    {
                        *guard = percent;
                        println!("[update] downloading {percent}% ({downloaded}/{total})");
                    }
                },
                &cancel,
            )?;
            println!("[update] staged={}", staged.root_dir.display());
            frameshelf_update::launch_apply_helper(&staged, restart_args)?;
            println!("[update] helper launched");
            Ok(())
        }
    }
}

fn main() {
    install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();

    // Early CLI modes that must run before UI/single-instance initialization.
    if args
        .iter()
        .any(|arg| arg.eq_ignore_ascii_case("--version") || arg == "-V")
    {
        println!("FrameShelf {}", frameshelf_update::current_version_text());
        return;
    }
    if let Some(install_dir) = frameshelf_update::apply::parse_recovery_args(&args) {
        frameshelf_update::apply::run_recovery_install(&install_dir);
        return;
    }
    if let Some(apply_args) = frameshelf_update::apply::parse_apply_args(&args) {
        let apply_args = match apply_args {
            Ok(apply_args) => apply_args,
            Err(error) => {
                eprintln!("FrameShelf 更新助手参数无效：{error}");
                std::process::exit(2);
            }
        };
        if let Err(error) = frameshelf_update::apply::run_apply_update(&apply_args) {
            eprintln!("FrameShelf 更新安装失败：{error}");
            std::process::exit(1);
        }
        return;
    }
    let update_manifest_override = flag_value(&args, "--update-manifest");
    if args
        .iter()
        .any(|arg| arg.eq_ignore_ascii_case("--update-auto"))
    {
        // 自动更新模式在独立进程中下载/暂存；与主 UI 同时运行会竞争安装目录与暂存目录，
        // 因此必须占用同一单实例互斥体。
        let _update_instance = match frameshelf_platform_win::single_instance::acquire(
            "Local\\FrameShelf.SingleInstance",
        ) {
            Ok(Some(guard)) => guard,
            Ok(None) => {
                eprintln!("FrameShelf: 已有实例正在运行，无法同时执行自动更新");
                std::process::exit(1);
            }
            Err(error) => {
                eprintln!("FrameShelf: 无法获取更新互斥体：{error}");
                std::process::exit(1);
            }
        };
        let restart_args = frameshelf_update::filter_restart_args(&args);
        if let Err(error) = run_auto_update(update_manifest_override.clone(), &restart_args) {
            eprintln!("[update] {error}");
            std::process::exit(1);
        }
        return;
    }

    // Single instance: activate the existing window and exit if already running.
    let _single_instance =
        match frameshelf_platform_win::single_instance::acquire("Local\\FrameShelf.SingleInstance")
        {
            Ok(Some(guard)) => Some(guard),
            Ok(None) => {
                frameshelf_platform_win::single_instance::activate_existing_instance("FrameShelf");
                return;
            }
            Err(error) => {
                eprintln!("FrameShelf: single-instance guard unavailable: {error}");
                None
            }
        };
    if let Ok(exe) = std::env::current_exe()
        && let Some(install_dir) = exe.parent()
    {
        frameshelf_update::apply::cleanup_stale_artifacts(install_dir);
    }
    let mut settings_init_error = None;
    let settings_service = match AppSettingsService::default_path() {
        Some(path) => match AppSettingsService::new(path) {
            Ok(service) => Some(Arc::new(service)),
            Err(error) => {
                settings_init_error =
                    Some(format!("设置文件路径无效（{error}），本次使用默认设置。"));
                None
            }
        },
        None => None,
    };
    // 暂时无法读取设置文件时（权限、占用等）不注入设置存储：本次会话绝不覆盖原文件。
    let (settings, settings_store, settings_notice) = match &settings_service {
        Some(service) => match service.load_checked() {
            frameshelf_core::services::settings::SettingsLoad::Loaded(settings) => {
                (settings, settings_service.clone(), None)
            }
            frameshelf_core::services::settings::SettingsLoad::Discarded { defaults, notice } => {
                (defaults, settings_service.clone(), Some(notice))
            }
            frameshelf_core::services::settings::SettingsLoad::Unreadable { defaults, error } => (
                defaults,
                None,
                Some(format!(
                    "设置文件暂时无法读取（{error}），本次使用默认设置且不会保存设置，原文件未被修改。"
                )),
            ),
        },
        None => (AppSettings::default(), None, settings_init_error),
    };

    let mpv_api = MpvApi::load_default().map(Arc::new);
    if let Err(error) = &mpv_api {
        eprintln!("FrameShelf: libmpv unavailable: {error}");
    }
    let factory_mpv_api = match &mpv_api {
        Ok(api) => Some(Arc::clone(api)),
        Err(_) => None,
    };
    let main_hwnd = Arc::new(Mutex::new(None::<isize>));
    let update_config =
        frameshelf_update::UpdateConfig::from_environment(update_manifest_override.clone());
    let services = AppServices {
        settings_store,
        name_comparer: Arc::new(WindowsNameComparer),
        factory: Some(Arc::new(AppLibraryFactory {
            mpv_api: factory_mpv_api,
        })),
        playback_backend: Some(Arc::new(AppPlaybackBackend { api: mpv_api })),
        window_activator: Some(Arc::new(AppWindowActivator {
            hwnd: Arc::clone(&main_hwnd),
        })),
        shell_actions: Some(Arc::new(AppShellActions)),
        update_backend: Some(Arc::new(AppUpdateBackend::new(
            update_config,
            frameshelf_update::filter_restart_args(&args),
        ))),
    };
    let mut state = AppState::new(settings.clone(), services);
    if let Some(notice) = settings_notice {
        state.show_info("旧版设置读取失败", notice);
    }

    // Startup library: --library takes precedence over the recent list.
    let startup_library = parse_library_arg(&args).or_else(|| {
        settings
            .recent_libraries
            .iter()
            .find(|item| Path::new(&item.path).is_dir())
            .map(|item| item.path.clone())
    });
    if let Some(path) = startup_library
        && Path::new(&path).is_dir()
    {
        state.open_library_async(path, None);
    }

    let min_size = (900.0, 480.0);
    let width = window_size::try_clamp(
        settings.window_width,
        settings.window_height,
        900.0,
        480.0,
        f64::INFINITY,
        f64::INFINITY,
    )
    .map(|(w, h)| (w as f32, h as f32))
    .unwrap_or((1320.0, 840.0));

    let spec = frameshelf_ui::app_spec("FrameShelf", width, AppState::default, Some(min_size));
    let hwnd_slot = Arc::clone(&main_hwnd);
    let mut app = spec
        .with_state(state)
        .on_window(move |window| {
            let _ = window.with_raw_handle(|handle| {
                if let RawWindowHandle::Win32(win32) = handle.as_raw()
                    && let Ok(mut guard) = hwnd_slot.lock()
                    && guard.is_none()
                {
                    *guard = Some(win32.hwnd.get());
                }
            });
        })
        .on_placement(on_placement)
        .on_close_request(|state, _tx| {
            // 文件操作进行中不允许直接退出：否则会留下“文件已移动、记录未更新”的资源库。
            if state.file_ops_active() > 0 {
                state.show_info(
                    "暂时无法关闭窗口",
                    "有文件操作正在进行（移动、重命名、删除或导入）。请等待它们完成后再关闭窗口。",
                );
                return rune::CloseResponse::Defer;
            }
            rune::CloseResponse::Close
        })
        .on_close(|state, _tx| {
            state.save_layout_snapshot();
        })
        .maximized(settings.window_maximized)
        .color_scheme(frameshelf_ui::theme::color_scheme(settings.theme))
        // 规避 Rune 的 Win32 分层 tooltip 丢字问题（anomalyco/rune#10712）：
        // 默认的 WindfoilChromium 会在 GPU 侧填充字形图集，弹层再用 CPU 绘制 tooltip 时，
        // 已由 GPU 填充的字形在 CPU 图集副本中为空。DirectWrite 的掩码始终写回 CPU 图集，
        // 不会出现空洞；待 Rune 修复该问题后可移除此设置恢复默认观感。
        .font_smoothing(rune::FontSmoothing::DirectWrite);
    if let (Some(left), Some(top)) = (settings.window_left, settings.window_top) {
        app = app.logical_position((left, top));
    }
    // Use the icon resource embedded by build.rs so Rune applies it to the
    // native title bar, taskbar and Alt+Tab for every window it creates.
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    app.run();
}

#[cfg(test)]
mod tests {
    use super::parse_library_arg;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parse_library_arg_accepts_both_forms_and_ignores_case() {
        assert_eq!(
            parse_library_arg(&args(&["--library", r"D:\Media\Lib"])),
            Some(r"D:\Media\Lib".to_string())
        );
        assert_eq!(
            parse_library_arg(&args(&["--LIBRARY=D:\\Media\\Lib"])),
            Some(r"D:\Media\Lib".to_string())
        );
        assert_eq!(
            parse_library_arg(&args(&["--other", "x", "--library", "C:\\Lib"])),
            Some("C:\\Lib".to_string())
        );
        assert_eq!(parse_library_arg(&args(&["--library"])), None);
        assert_eq!(parse_library_arg(&args(&["--other"])), None);
        assert_eq!(parse_library_arg(&[]), None);
    }
}
