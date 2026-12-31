//! The file that updates NightRust on a phone. MainActivity.java hands it to Android, which asks first.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How its name in a release starts and ends.
pub const NAME: (&str, &str) = ("nightrust-", ".apk");
/// Another start that is accepted, for when the file is named after Nightline.
pub const ALSO: &str = "nightline-";
/// Waits here for MainActivity.java.
static READY: Mutex<Option<String>> = Mutex::new(None);

pub fn folder() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("update")
}

pub fn open(apk: &Path) -> Result<(), String> {
    *READY.lock().unwrap() = Some(apk.to_string_lossy().into_owned());
    Ok(())
}
pub fn take() -> Option<String> {
    READY.lock().unwrap().take()
}

pub fn sha256(bytes: &[u8]) -> Option<String> {
    let sum = ring::digest::digest(&ring::digest::SHA256, bytes);
    Some(sum.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}
