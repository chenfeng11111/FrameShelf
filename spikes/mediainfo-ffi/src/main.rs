//! Spike: read video metadata through the MediaInfo C API via `libloading`.

mod mediainfo;

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use mediainfo::{
    INFO_MEASURE, INFO_NAME, INFO_TEXT, MediaInfo, STREAM_AUDIO, STREAM_GENERAL, STREAM_IMAGE,
    STREAM_VIDEO,
};

const HELP: &str = "\
mediainfo-ffi - MediaInfo C API dynamic-loading spike

USAGE:
    mediainfo-ffi --dll <PATH> [OPTIONS] <FILE>...
    mediainfo-ffi [OPTIONS] <FILE>...        (PATH from MEDIAINFO_DLL)

OPTIONS:
    --dll <PATH>   Path to libmediainfo.dll (defaults to env MEDIAINFO_DLL)
    --json         Print one JSON object per file instead of key: value lines
    --raw          Also print raw InfoKind/option probes used by the spike
    --inform       Print MediaInfo_Inform() report for each file
    --bench <N>    Extract the first file N times in-process and print timing
    --version      Print MediaInfo version (MediaInfo_Option(NULL, \"Info_Version\"))
    --help, -h     Show this help

NOTES:
    The DLL is never copied into the repository. A known copy lives at
    legacy/wpf/src/FrameShelf.App/bin/Debug/<tfm>/runtimes/win-x64/native/libmediainfo.dll
    or under %USERPROFILE%\\.nuget\\packages\\mediainfo.core.native\\<ver>\\runtimes\\win-x64\\native\\.
";

#[derive(Default)]
struct Args {
    dll: Option<PathBuf>,
    files: Vec<PathBuf>,
    json: bool,
    raw: bool,
    inform: bool,
    bench: Option<usize>,
    version: bool,
    help: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = env::args_os().skip(1);
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        match text.as_str() {
            "--dll" => {
                let value = it.next().ok_or("--dll requires a path")?;
                args.dll = Some(PathBuf::from(value));
            }
            "--json" => args.json = true,
            "--raw" => args.raw = true,
            "--inform" => args.inform = true,
            "--bench" => {
                let value = it.next().ok_or("--bench requires a count")?;
                let count = value
                    .to_string_lossy()
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --bench count: {value:?}"))?;
                args.bench = Some(count);
            }
            "--version" => args.version = true,
            "--help" | "-h" => args.help = true,
            _ if text.starts_with("--dll=") => {
                args.dll = Some(PathBuf::from(&text["--dll=".len()..]));
            }
            _ if text.starts_with('-') => return Err(format!("unknown option: {text}")),
            _ => args.files.push(PathBuf::from(arg)),
        }
    }
    Ok(args)
}

/// Trimmed non-empty value, matching the legacy `Clean` helper.
fn clean(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn parse_positive_i64(value: &str) -> Option<i64> {
    value.trim().parse::<i64>().ok().filter(|v| *v > 0)
}

fn parse_f64(value: &str) -> Option<f64> {
    value.trim().parse::<f64>().ok()
}

/// Result shaped like the legacy `MediaMetadata` record.
#[derive(Debug, Default)]
struct Extracted {
    width: Option<i64>,
    height: Option<i64>,
    duration_ms: Option<f64>,
    video_codec: Option<String>,
    audio_codec: Option<String>,
    bitrate_bps: Option<i64>,
    frame_rate: Option<f64>,
    frame_rate_num: Option<i64>,
    frame_rate_den: Option<i64>,
    general_format: Option<String>,
    size_bytes: Option<u64>,
    overall_bit_rate: Option<String>,
    video_count: usize,
    audio_count: usize,
}

impl Extracted {
    fn is_empty(&self) -> bool {
        self.width.is_none()
            && self.height.is_none()
            && self.duration_ms.is_none()
            && self.video_codec.is_none()
            && self.audio_codec.is_none()
            && self.bitrate_bps.is_none()
            && self.frame_rate.is_none()
    }
}

/// Legacy `MediaInfoMetadataService.Build` semantics, reading from the C API.
fn extract(mi: &MediaInfo<'_>, path: &Path) -> Extracted {
    let mut out = Extracted {
        video_count: mi.count(STREAM_VIDEO),
        audio_count: mi.count(STREAM_AUDIO),
        general_format: clean(&mi.get(STREAM_GENERAL, 0, "Format", INFO_TEXT)),
        overall_bit_rate: clean(&mi.get(STREAM_GENERAL, 0, "OverallBitRate", INFO_TEXT)),
        ..Extracted::default()
    };

    if out.video_count > 0 {
        out.width = parse_positive_i64(&mi.get(STREAM_VIDEO, 0, "Width", INFO_TEXT));
        out.height = parse_positive_i64(&mi.get(STREAM_VIDEO, 0, "Height", INFO_TEXT));
        out.video_codec = clean(&mi.get(STREAM_VIDEO, 0, "Format", INFO_TEXT));
        out.frame_rate_num =
            parse_positive_i64(&mi.get(STREAM_VIDEO, 0, "FrameRate_Num", INFO_TEXT));
        out.frame_rate_den =
            parse_positive_i64(&mi.get(STREAM_VIDEO, 0, "FrameRate_Den", INFO_TEXT));
        let rate = match (out.frame_rate_num, out.frame_rate_den) {
            (Some(num), Some(den)) => Some(num as f64 / den as f64),
            _ => parse_f64(&mi.get(STREAM_VIDEO, 0, "FrameRate", INFO_TEXT)),
        };
        out.frame_rate = rate.filter(|r| r.is_finite() && *r > 0.0 && *r <= 1000.0);
    }

    if out.audio_count > 0 {
        out.audio_codec = clean(&mi.get(STREAM_AUDIO, 0, "Format", INFO_TEXT));
    }

    out.duration_ms = parse_f64(&mi.get(STREAM_GENERAL, 0, "Duration", INFO_TEXT))
        .filter(|ms| ms.is_finite() && *ms > 0.0);

    // Legacy ComputeBitrate: round(size * 8 / duration_seconds), ties to even.
    // MediaInfo 26.x exposes the file size as "FileSize" (the old "Size" name
    // is empty); fall back to the filesystem length like the legacy code does.
    if let Some(duration_ms) = out.duration_ms {
        let size = ["FileSize", "Size"]
            .iter()
            .find_map(|name| {
                mi.get(STREAM_GENERAL, 0, name, INFO_TEXT)
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .filter(|v| *v > 0)
            })
            .or_else(|| {
                std::fs::metadata(path)
                    .ok()
                    .map(|m| m.len())
                    .filter(|v| *v > 0)
            });
        out.size_bytes = size;
        if let Some(size) = size {
            let bps = size as f64 * 8.0 / (duration_ms / 1000.0);
            if bps.is_finite() && bps >= 0.0 {
                out.bitrate_bps = Some(bps.round_ties_even() as i64);
            }
        }
    }

    out
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_opt_str(value: Option<&str>) -> String {
    match value {
        Some(v) => format!("\"{}\"", json_escape(v)),
        None => "null".to_string(),
    }
}

fn json_opt_num<T: std::fmt::Display>(value: Option<T>) -> String {
    match value {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    }
}

fn print_json(path: &Path, opened: bool, state: usize, data: &Extracted, empty_row: bool) {
    let duration_s = data.duration_ms.map(|ms| ms / 1000.0);
    println!(
        "{{\"file\":\"{}\",\"open\":{},\"state\":{},\"empty\":{},\"width\":{},\"height\":{},\"durationMs\":{},\"durationSeconds\":{},\"videoCodec\":{},\"audioCodec\":{},\"bitrateBps\":{},\"frameRate\":{},\"frameRateNum\":{},\"frameRateDen\":{},\"generalFormat\":{},\"sizeBytes\":{},\"overallBitRateText\":{},\"videoCount\":{},\"audioCount\":{}}}",
        json_escape(&path.display().to_string()),
        opened,
        state,
        empty_row,
        json_opt_num(data.width),
        json_opt_num(data.height),
        json_opt_num(data.duration_ms),
        json_opt_num(duration_s),
        json_opt_str(data.video_codec.as_deref()),
        json_opt_str(data.audio_codec.as_deref()),
        json_opt_num(data.bitrate_bps),
        json_opt_num(data.frame_rate),
        json_opt_num(data.frame_rate_num),
        json_opt_num(data.frame_rate_den),
        json_opt_str(data.general_format.as_deref()),
        json_opt_num(data.size_bytes),
        json_opt_str(data.overall_bit_rate.as_deref()),
        data.video_count,
        data.audio_count
    );
}

fn print_text(path: &Path, opened: bool, state: usize, data: &Extracted, empty_row: bool) {
    println!("file: {}", path.display());
    println!("  open: {opened}  state: {state}  empty_metadata_row: {empty_row}");
    if data.is_empty() {
        println!("  (no usable metadata)");
        return;
    }
    let duration_s = data.duration_ms.map(|ms| ms / 1000.0);
    println!("  width: {}", json_opt_num(data.width));
    println!("  height: {}", json_opt_num(data.height));
    println!(
        "  duration_ms: {}  duration_s: {}",
        json_opt_num(data.duration_ms),
        duration_s
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "null".into())
    );
    println!(
        "  video_codec: {}",
        json_opt_str(data.video_codec.as_deref())
    );
    println!(
        "  audio_codec: {}",
        json_opt_str(data.audio_codec.as_deref())
    );
    println!("  bitrate_bps: {}", json_opt_num(data.bitrate_bps));
    println!(
        "  frame_rate: {}  (num={}, den={})",
        data.frame_rate
            .map(|v| format!("{v:.6}"))
            .unwrap_or_else(|| "null".into()),
        json_opt_num(data.frame_rate_num),
        json_opt_num(data.frame_rate_den)
    );
    println!(
        "  general_format: {}  overall_bitrate_text: {}  size_bytes: {}",
        json_opt_str(data.general_format.as_deref()),
        json_opt_str(data.overall_bit_rate.as_deref()),
        json_opt_num(data.size_bytes)
    );
    println!(
        "  streams: video={} audio={}",
        data.video_count, data.audio_count
    );
}

fn print_raw(mi: &mut MediaInfo<'_>) {
    println!("  -- raw probes (ReadByHuman=0) --");
    let _ = mi.option("ReadByHuman", "0");
    for (label, kind, number, param) in [
        ("General.Duration", STREAM_GENERAL, 0usize, "Duration"),
        ("General.FileSize", STREAM_GENERAL, 0, "FileSize"),
        ("General.Size", STREAM_GENERAL, 0, "Size"),
        (
            "General.OverallBitRate",
            STREAM_GENERAL,
            0,
            "OverallBitRate",
        ),
        ("Video.Format", STREAM_VIDEO, 0, "Format"),
        ("Video.Width", STREAM_VIDEO, 0, "Width"),
        ("Video.FrameRate", STREAM_VIDEO, 0, "FrameRate"),
        ("Video.FrameRate_Num", STREAM_VIDEO, 0, "FrameRate_Num"),
        ("Video.FrameRate_Den", STREAM_VIDEO, 0, "FrameRate_Den"),
    ] {
        let name = mi.get(kind, number, param, INFO_NAME);
        let text = mi.get(kind, number, param, INFO_TEXT);
        let measure = mi.get(kind, number, param, INFO_MEASURE);
        println!("  {label}: Name={name:?} Text={text:?} Measure={measure:?}");
    }
    let _ = mi.option("ReadByHuman", "1");
    println!("  -- raw probes (ReadByHuman=1) --");
    for (label, kind, number, param) in [
        ("General.Duration", STREAM_GENERAL, 0usize, "Duration"),
        ("Video.Width", STREAM_VIDEO, 0, "Width"),
    ] {
        let text = mi.get(kind, number, param, INFO_TEXT);
        let measure = mi.get(kind, number, param, INFO_MEASURE);
        println!("  {label}: Text={text:?} Measure={measure:?}");
    }
    println!(
        "  Count_Get: general={} video={} audio={} image={}",
        mi.count(STREAM_GENERAL),
        mi.count(STREAM_VIDEO),
        mi.count(STREAM_AUDIO),
        mi.count(STREAM_IMAGE)
    );
    if mi.count(STREAM_IMAGE) > 0 {
        let format = mi.get(STREAM_IMAGE, 0, "Format", INFO_TEXT);
        let width = mi.get(STREAM_IMAGE, 0, "Width", INFO_TEXT);
        let height = mi.get(STREAM_IMAGE, 0, "Height", INFO_TEXT);
        println!("  Image[0]: Format={format:?} Width={width:?} Height={height:?}");
    }
    let _ = mi.option("ReadByHuman", "0");
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };

    if args.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }

    let dll = args
        .dll
        .clone()
        .or_else(|| env::var_os("MEDIAINFO_DLL").map(PathBuf::from));
    let Some(dll) = dll else {
        eprintln!("error: no DLL path (use --dll <PATH> or set MEDIAINFO_DLL)\n\n{HELP}");
        return ExitCode::from(2);
    };

    let lib = match mediainfo::MediaInfoLib::load(&dll) {
        Ok(lib) => lib,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let version = lib.option_static("Info_Version", "");
    if args.version {
        println!("{}", version.trim());
        return ExitCode::SUCCESS;
    }

    if args.files.is_empty() {
        eprintln!("error: no input files\n\n{HELP}");
        return ExitCode::from(2);
    }

    if let Some(iterations) = args.bench {
        let file = &args.files[0];
        let iterations = iterations.max(1);
        let started = Instant::now();
        let mut opened = 0usize;
        for _ in 0..iterations {
            let mut handle = match lib.new_handle() {
                Some(h) => h,
                None => {
                    eprintln!("error: MediaInfo_New returned NULL");
                    return ExitCode::from(1);
                }
            };
            let _ = handle.option("ReadByHuman", "0");
            let _ = handle.option("Internet", "no");
            if handle.open(file) {
                let _ = extract(&handle, file);
                opened += 1;
            }
        }
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;
        println!(
            "bench: {} iterations on {}: total {:.2} ms, avg {:.3} ms/iteration (opened {})",
            iterations,
            file.display(),
            total_ms,
            total_ms / iterations as f64,
            opened
        );
        return ExitCode::SUCCESS;
    }

    if !args.json {
        println!("MediaInfo: {}", version.trim());
    }

    let mut failures = 0usize;
    for file in &args.files {
        let mut handle = match lib.new_handle() {
            Some(h) => h,
            None => {
                eprintln!("error: MediaInfo_New returned NULL");
                return ExitCode::from(1);
            }
        };

        // Option usage: keep numeric values raw and disable network access.
        let _ = handle.option("ReadByHuman", "0");
        let _ = handle.option("Internet", "no");

        let opened = handle.open(file);
        let state = handle.state();
        let data = if opened {
            extract(&handle, file)
        } else {
            Extracted::default()
        };
        let empty_row = opened && data.is_empty();
        if !opened {
            failures += 1;
        }

        if args.json {
            print_json(file, opened, state, &data, empty_row);
        } else {
            print_text(file, opened, state, &data, empty_row);
            if args.raw && opened {
                print_raw(&mut handle);
            }
            if args.inform && opened {
                println!("  -- Inform --\n{}", handle.inform().trim_end());
            }
        }
        // handle dropped here: MediaInfo_Close + MediaInfo_Delete
    }

    // A file that cannot be opened is reported as data, not a crash. Exit code
    // is 0 as long as the DLL loaded and every input was processed.
    let _ = failures;
    ExitCode::SUCCESS
}
