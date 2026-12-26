//! nightrust-music needs Microsoft's WebView2Loader.dll beside it; put it where cargo puts the exe.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=vendor/WebView2Loader.dll");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    // OUT_DIR is <target>/<profile>/build/<package>/out; test programs run from <profile>/deps.
    let profile = out.ancestors().nth(3).unwrap();
    for dir in [profile.to_path_buf(), profile.join("deps")] {
        if let Err(e) = std::fs::copy(Path::new("vendor/WebView2Loader.dll"), dir.join("WebView2Loader.dll")) {
            println!("cargo:warning=WebView2Loader.dll was not copied to {}: {e}", dir.display());
        }
    }
}
