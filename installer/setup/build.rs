//! Embeds the installer made by nightrust.iss, plus the icon. Use ../build.ps1 to run every step.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    // Tests can carry another installer, so they never touch an installed NightRust.
    println!("cargo:rerun-if-env-changed=SETUP_INNER");
    let inner = std::env::var_os("SETUP_INNER")
        .map_or(here.join("../../target/installer/parts/nightrust-setup-inner.exe"), PathBuf::from);
    println!("cargo:rerun-if-changed={}", inner.display());
    println!("cargo:rerun-if-changed=../nightrust.ico");
    println!("cargo:rerun-if-env-changed=SETUP_FILES");
    assert!(inner.exists(), "run installer/build.ps1, which makes {} first", inner.display());
    std::fs::copy(&inner, out.join("inner.exe")).unwrap();

    std::fs::copy(here.join("../nightrust.ico"), out.join("app.ico")).unwrap();
    let v = std::env::var("CARGO_PKG_VERSION").unwrap();
    let commas = v.replace('.', ",");
    let rc = format!(
        "1 ICON \"app.ico\"\n1 VERSIONINFO\nFILEVERSION {commas},0\nPRODUCTVERSION {commas},0\nBEGIN\n\
         BLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\nVALUE \"CompanyName\", \"4XW1N\"\n\
         VALUE \"FileDescription\", \"NightRust setup\"\nVALUE \"ProductName\", \"NightRust\"\nVALUE \"ProductVersion\", \"{v}\"\n\
         VALUE \"FileVersion\", \"{v}\"\nEND\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n"
    );
    std::fs::write(out.join("app.rc"), rc).unwrap();
    match Command::new("windres").current_dir(&out).args(["app.rc", "-O", "coff", "-o", "app.o"]).status() {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", out.join("app.o").display()),
        _ => println!("cargo:warning=windres was not found, so the setup has no icon"),
    }
}
