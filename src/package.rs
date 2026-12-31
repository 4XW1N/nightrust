//! The file that updates NightRust on Windows: its setup.
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Security::Cryptography::*;

/// How its name in a release starts and ends.
pub const NAME: (&str, &str) = ("nightline-setup-", ".exe");
/// Another start that is accepted: the one from before the app was called Nightline.
pub const ALSO: &str = "nightrust-setup-";

pub fn folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("nightrust").join("update")
}

/// It closes the installed NightRust, replaces it and opens it again.
pub fn open(setup: &Path) -> Result<(), String> {
    Command::new(setup)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/REOPEN=1"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("The setup could not start: {e}"))
}

pub fn sha256(bytes: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) }.ok().ok()?;
    Some(out.iter().map(|b| format!("{b:02x}")).collect())
}
