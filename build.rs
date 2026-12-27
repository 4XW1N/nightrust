//! NightRust needs Microsoft's WebView2Loader.dll and the ad blocker (uBlock Origin Lite, unmodified, GPL-3.0)
//! beside it; put them where cargo puts the exe.
use std::path::{Path, PathBuf};

const BLOCKER: &str = "vendor/uBOLite_2026.1223.54.edge.zip";

fn main() {
    println!("cargo:rerun-if-changed=vendor/WebView2Loader.dll");
    println!("cargo:rerun-if-changed={BLOCKER}");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    // OUT_DIR is <target>/<profile>/build/<package>/out; test programs run from <profile>/deps.
    let profile = out.ancestors().nth(3).unwrap();
    for dir in [profile.to_path_buf(), profile.join("deps")] {
        if let Err(e) = std::fs::copy(Path::new("vendor/WebView2Loader.dll"), dir.join("WebView2Loader.dll")) {
            println!("cargo:warning=WebView2Loader.dll was not copied to {}: {e}", dir.display());
        }
    }
    // Windows' own tar also unpacks zip files.
    let folder = profile.join("adblock");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe");
    let done = std::process::Command::new(tar).arg("-xf").arg(BLOCKER).arg("-C").arg(&folder).status();
    assert!(done.is_ok_and(|s| s.success()), "the ad blocker could not be unpacked");
}
