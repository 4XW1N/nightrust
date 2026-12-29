//! Keeps the Spotify sign-in for direct.rs between starts, so Spotify's page can stay closed.
//! Windows encrypts it for this user on this PC; it is only kept while direct lists are switched on.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::core::PCWSTR;

/// Beside the sign-ins WebView2 keeps.
fn file() -> PathBuf {
    if cfg!(test) {
        return crate::config::data_dir().join("spotify-session");
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("nightrust").join("spotify-session")
}

fn crypt(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if lock {
            CryptProtectData(&from, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        } else {
            CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(out)
    }
}

/// Without a saved sign-in Spotify's page opens once at the next start, so a failure here does no harm.
pub fn save(cookie: &str, zone: &str) {
    save_to(&file(), cookie, zone);
}
fn save_to(path: &Path, cookie: &str, zone: &str) {
    let Some(data) = crypt(json!({"cookie": cookie, "zone": zone}).to_string().as_bytes(), true) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, data);
}

/// The cookie and the time zone.
pub fn load() -> Option<(String, String)> {
    load_from(&file())
}
fn load_from(path: &Path) -> Option<(String, String)> {
    let v: Value = serde_json::from_slice(&crypt(&std::fs::read(path).ok()?, false)?).ok()?;
    let cookie = v["cookie"].as_str().filter(|c| !c.is_empty())?;
    Some((cookie.into(), v["zone"].as_str().unwrap_or("").into()))
}

pub fn forget() {
    let _ = std::fs::remove_file(file());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_is_kept_encrypted() {
        let path = std::env::temp_dir().join(format!("nightrust-session-{}", std::process::id()));
        assert_eq!(load_from(&path), None);
        save_to(&path, "made-up-cookie", "Europe/Paris");
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"made-up"));
        assert_eq!(load_from(&path), Some(("made-up-cookie".into(), "Europe/Paris".into())));
        std::fs::write(&path, b"damaged").unwrap();
        assert_eq!(load_from(&path), None);
        std::fs::remove_file(&path).unwrap();
    }
}
