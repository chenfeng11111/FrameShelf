use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    // Prefer PATH first (useful when rc.exe is already available).
    if Command::new("rc.exe")
        .arg("/?")
        .output()
        .map(|output| output.status.success() || !output.stderr.is_empty())
        .unwrap_or(false)
    {
        return Some(PathBuf::from("rc.exe"));
    }

    let kits_root = env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"))
        .join("Windows Kits")
        .join("10")
        .join("bin");
    let mut versions: Vec<PathBuf> = fs::read_dir(&kits_root)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for version in versions {
        let candidate = version.join("x64").join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Build the version resource from Cargo's package version so `Cargo.toml`
/// stays the single source of truth.
fn render_version_rc(icon_path: &str, package_version: &str) -> String {
    let mut parts = package_version.split('.').map(|part| {
        part.parse::<u16>()
            .unwrap_or_else(|_| panic!("invalid CARGO_PKG_VERSION component: {part}"))
    });
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    let icon_path = icon_path.replace('\\', "/");
    let display = format!("{major}.{minor}.{patch}");
    format!(
        "1 ICON \"{icon_path}\"\n\
\n\
1 VERSIONINFO\n\
FILEVERSION {major},{minor},{patch},0\n\
PRODUCTVERSION {major},{minor},{patch},0\n\
FILEFLAGSMASK 0x3fL\n\
FILEFLAGS 0x0L\n\
FILEOS 0x40004L\n\
FILETYPE 0x1L\n\
FILESUBTYPE 0x0L\n\
BEGIN\n\
    BLOCK \"StringFileInfo\"\n\
    BEGIN\n\
        BLOCK \"040904B0\"\n\
        BEGIN\n\
            VALUE \"CompanyName\", \"FrameShelf contributors\"\n\
            VALUE \"FileDescription\", \"FrameShelf\"\n\
            VALUE \"FileVersion\", \"{display}\"\n\
            VALUE \"InternalName\", \"frameshelf\"\n\
            VALUE \"LegalCopyright\", \"GPL-2.0-or-later\"\n\
            VALUE \"OriginalFilename\", \"frameshelf.exe\"\n\
            VALUE \"ProductName\", \"FrameShelf\"\n\
            VALUE \"ProductVersion\", \"{display}\"\n\
        END\n\
    END\n\
    BLOCK \"VarFileInfo\"\n\
    BEGIN\n\
        VALUE \"Translation\", 0x409, 1200\n\
    END\n\
END\n"
    )
}

fn main() {
    println!("cargo:rerun-if-changed=assets/FrameShelf.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("out dir"));
    let icon_path = manifest_dir.join("assets").join("FrameShelf.ico");
    let rc_path = out_dir.join("frameshelf-version.rc");
    let res_path = out_dir.join("frameshelf.res");
    let package_version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let rc_text = render_version_rc(&icon_path.to_string_lossy(), &package_version);
    fs::write(&rc_path, rc_text).expect("write generated version resource script");

    let Some(rc_exe) = find_rc_exe() else {
        if env::var("PROFILE").as_deref() == Ok("release") {
            panic!("rc.exe not found; release build requires embedded icon/version resource");
        }
        println!("cargo:warning=rc.exe not found; skipping icon/version resource embedding");
        return;
    };

    if res_path.exists() {
        let _ = fs::remove_file(&res_path);
    }

    let status = Command::new(&rc_exe)
        .current_dir(&manifest_dir)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    match status {
        Ok(status) if status.success() && res_path.is_file() => {
            let res_arg = format!("{}", res_path.display());
            println!("cargo:rustc-link-arg-bins={res_arg}");
        }
        Ok(status) => {
            if env::var("PROFILE").as_deref() == Ok("release") {
                panic!("rc.exe failed with status {status}; cannot embed icon/version resource");
            }
            println!(
                "cargo:warning=rc.exe failed with status {status}; skipping icon/version resource embedding"
            );
        }
        Err(error) => {
            if env::var("PROFILE").as_deref() == Ok("release") {
                panic!("failed to run rc.exe ({error}); cannot embed icon/version resource");
            }
            println!(
                "cargo:warning=failed to run rc.exe ({error}); skipping icon/version resource embedding"
            );
        }
    }
}
