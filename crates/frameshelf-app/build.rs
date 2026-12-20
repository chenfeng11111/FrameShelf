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

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/FrameShelf.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("out dir"));
    let rc_path = manifest_dir.join("app.rc");
    let res_path = out_dir.join("frameshelf.res");

    let Some(rc_exe) = find_rc_exe() else {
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
            println!(
                "cargo:warning=rc.exe failed with status {status}; skipping icon/version resource embedding"
            );
        }
        Err(error) => {
            println!(
                "cargo:warning=failed to run rc.exe ({error}); skipping icon/version resource embedding"
            );
        }
    }
}
