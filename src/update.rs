//! Finds newer releases on GitHub and installs one when asked to.
use crate::{lyrics, package};
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/4XW1N/nightrust/releases/latest";
/// Updates come from here and nowhere else.
const FILES: &str = "https://github.com/4XW1N/nightrust/releases/download/";
/// Far larger than any so far.
const MOST: u64 = 200 << 20;

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: String,
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Unknown,
    Checking,
    Current,
    Available(Release),
    /// Share downloaded, 0..1.
    Downloading(f32),
    /// The setup is running and NightRust has to make way for it, or Android is asking about it.
    Installing,
    Failed(String),
}
pub type Shared = Arc<Mutex<State>>;

#[derive(Deserialize)]
struct Reply {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

/// "v1.2" -> [1, 2, 0]
fn numbers(s: &str) -> Option<[u32; 3]> {
    let mut out = [0; 3];
    let parts: Vec<&str> = s.trim().trim_start_matches('v').split('.').collect();
    if parts.len() > 3 {
        return None;
    }
    for (to, p) in out.iter_mut().zip(parts) {
        *to = p.parse().ok()?;
    }
    Some(out)
}

/// Whether a file is named like an update, under the current name or the other one.
fn ours(name: &str) -> bool {
    name.starts_with(package::NAME.0) || name.starts_with(package::ALSO)
}

/// The release in GitHub's answer, if it is newer than `current` and safe to install.
fn newer(json: &str, current: &str) -> Result<Option<Release>, String> {
    let r: Reply = serde_json::from_str(json).map_err(|_| "GitHub's answer made no sense")?;
    if numbers(&r.tag_name).ok_or("The newest version has an unknown number")? <= numbers(current).unwrap_or_default() {
        return Ok(None);
    }
    let a = r
        .assets
        .into_iter()
        .find(|a| ours(&a.name) && a.name.ends_with(package::NAME.1))
        .ok_or("The newest version is not out for this device yet")?;
    let sha256 = a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).ok_or("The update has no checksum")?;
    if !a.browser_download_url.starts_with(FILES) || a.size > MOST {
        return Err("The update is not where it should be".into());
    }
    let version = r.tag_name.trim_start_matches('v').to_string();
    Ok(Some(Release { version, sha256: sha256.to_lowercase(), url: a.browser_download_url, size: a.size }))
}

pub fn check(state: &Shared) {
    {
        let mut s = state.lock().unwrap();
        if matches!(*s, State::Checking | State::Downloading(_) | State::Installing) {
            return;
        }
        *s = State::Checking;
    }
    let state = state.clone();
    std::thread::spawn(move || {
        let found = lyrics::agent()
            .get(LATEST)
            .call()
            .and_then(|mut r| r.body_mut().read_to_string())
            .map_err(|_| "Can't reach GitHub".to_string())
            .and_then(|json| newer(&json, VERSION));
        *state.lock().unwrap() = match found {
            Ok(Some(r)) => State::Available(r),
            Ok(None) => State::Current,
            Err(e) => State::Failed(e),
        };
    });
}

pub fn install(state: &Shared) {
    let release = {
        let mut s = state.lock().unwrap();
        let State::Available(r) = &*s else { return };
        let r = r.clone();
        *s = State::Downloading(0.0);
        r
    };
    let state = state.clone();
    std::thread::spawn(move || {
        let done = download(&release, |k| *state.lock().unwrap() = State::Downloading(k)).and_then(|file| package::open(&file));
        *state.lock().unwrap() = match done {
            Ok(_) => State::Installing,
            Err(e) => State::Failed(e),
        };
    });
}

/// Where the downloaded update lies.
pub fn file() -> PathBuf {
    package::folder().join(format!("{}update{}", package::NAME.0, package::NAME.1))
}

/// Removes the file left by the last update.
pub fn tidy() {
    if let Ok(files) = std::fs::read_dir(package::folder()) {
        for f in files.flatten().filter(|f| ours(&f.file_name().to_string_lossy())) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

fn download(r: &Release, progress: impl Fn(f32)) -> Result<PathBuf, String> {
    let lost = |_| "The download was interrupted".to_string();
    let disk = |e: std::io::Error| format!("The update could not be saved: {e}");
    let mut answer = lyrics::agent()
        .get(&r.url)
        .config()
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .call()
        .map_err(|_| "Can't reach GitHub".to_string())?;
    let mut from = answer.body_mut().as_reader();
    let mut bytes = Vec::with_capacity(r.size as usize);
    let mut part = vec![0u8; 256 << 10];
    loop {
        let n = from.read(&mut part).map_err(lost)?;
        if n == 0 {
            break;
        }
        bytes.extend(&part[..n]);
        if bytes.len() as u64 > r.size {
            return Err("The download is not the right file".into());
        }
        progress(bytes.len() as f32 / r.size.max(1) as f32);
    }
    if bytes.len() as u64 != r.size || package::sha256(&bytes).as_deref() != Some(&r.sha256) {
        return Err("The download is damaged. Try again.".into());
    }
    std::fs::create_dir_all(package::folder()).map_err(disk)?;
    let path = file();
    std::fs::File::create(&path).and_then(|mut f| f.write_all(&bytes)).map_err(disk)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(tag: &str, url: &str, digest: &str) -> String {
        let name = format!("{}9{}", package::NAME.0, package::NAME.1);
        format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"other.zip","browser_download_url":"","size":1,"digest":null}},{{"name":"{name}","browser_download_url":"{url}","size":5,"digest":{digest}}}]}}"#)
    }

    #[test]
    fn only_newer_versions_are_offered() {
        let url = format!("{FILES}v1.10/nightrust-setup-9.exe");
        let json = reply("v1.10", &url, "\"sha256:AB\"");
        assert_eq!(newer(&json, "1.9.3").unwrap().unwrap().version, "1.10");
        assert_eq!(newer(&json, "1.10.0"), Ok(None));
        assert_eq!(newer(&json, "2.0.0"), Ok(None));
        assert!(newer(&reply("next", &url, "\"sha256:AB\""), "1.0.0").is_err());
    }

    #[test]
    fn setups_without_a_checksum_or_from_elsewhere_are_refused() {
        assert!(newer(&reply("v9", &format!("{FILES}v9/x.exe"), "null"), "1.0.0").is_err());
        assert!(newer(&reply("v9", "https://example.com/x.exe", "\"sha256:AB\""), "1.0.0").is_err());
    }

    #[test]
    fn both_names_are_accepted() {
        let json = reply("v9", &format!("{FILES}v9/x"), "\"sha256:AB\"");
        let other = json.replace(package::NAME.0, package::ALSO);
        assert_ne!(json, other);
        assert!(newer(&json, "1.0.0").unwrap().is_some());
        assert!(newer(&other, "1.0.0").unwrap().is_some());
        assert!(newer(&json.replace(package::NAME.0, "someone-"), "1.0.0").is_err());
    }

    #[test]
    fn checksums() {
        assert_eq!(package::sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn damaged_answers_are_never_installed() {
        let url = format!("{FILES}v9.9/nightrust-setup-9.exe");
        let good: Vec<char> = reply("v9.9", &url, "\"sha256:AB\"").chars().collect();
        for at in 0..good.len() {
            for with in ["", "\"", "}", "0", "-", "é", "null", "../"] {
                let t: String = good[..at].iter().copied().chain(with.chars()).chain(good[at + 1..].iter().copied()).collect();
                if let Ok(Some(r)) = newer(&t, "1.0.0") {
                    assert!(r.url.starts_with(FILES) && r.size <= MOST, "{t}");
                }
            }
        }
    }
}
