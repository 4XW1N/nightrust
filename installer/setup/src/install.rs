//! Runs the embedded Inno Setup installer silently and reports how far it is.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

static INNER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/inner.exe"));
const UNINSTALL: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{6B0C7C52-3C0B-4E0E-9C39-5B0D1B7A7E11}_is1";
const WEBVIEW2: &str = "Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

#[derive(Default)]
pub struct Work {
    pub progress: f32,
    pub result: Option<Result<(), [String; 2]>>,
}

fn read(root: HKEY, key: &str, value: &str) -> Option<String> {
    let (key, value) = (crate::painter::wide(key), crate::painter::wide(value));
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    let n = buf.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// The installed app, if there is one.
pub fn installed() -> Option<PathBuf> {
    let exe = Path::new(&read(HKEY_CURRENT_USER, UNINSTALL, "InstallLocation")?).join("nightrust.exe");
    exe.exists().then_some(exe)
}

/// Where NightRust goes unless another folder is chosen; the same as in nightrust.iss.
pub fn usual_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs\\nightrust")
}

/// The app gets a folder of its own inside the picked one, so it never mixes with other files.
pub fn own_folder(picked: &Path) -> PathBuf {
    let own = picked.file_name().is_some_and(|n| n.eq_ignore_ascii_case("nightrust"));
    if own { picked.to_path_buf() } else { picked.join("nightrust") }
}

/// The folder itself or the closest one above it that exists.
pub fn existing(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|p| p.is_dir())
}

/// Whether NightRust can be installed here without administrator rights.
pub fn writable(folder: &Path) -> bool {
    let Some(base) = existing(folder) else { return false };
    // A folder, not a file: Windows lets everyone make folders, but not files, at the top of C:.
    let probe = base.join(format!("nightrust-setup-check-{}", std::process::id()));
    std::fs::create_dir(&probe).is_ok() && std::fs::remove_dir(&probe).is_ok()
}

pub fn has_webview2() -> bool {
    [(HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\"), (HKEY_CURRENT_USER, "Software\\")]
        .iter()
        .any(|(root, at)| read(*root, &format!("{at}{WEBVIEW2}"), "pv").is_some_and(|v| !v.is_empty() && v != "0.0.0.0"))
}

/// A new folder of our own holding the installer; removed by `Drop` unless kept.
struct Unpacked {
    dir: PathBuf,
    keep: bool,
}
impl Unpacked {
    fn new() -> std::io::Result<Unpacked> {
        let stamp = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!("nightrust-setup-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let u = Unpacked { dir, keep: false };
        std::fs::write(u.exe(), INNER)?;
        Ok(u)
    }
    fn exe(&self) -> PathBuf {
        self.dir.join("nightrust-setup.exe")
    }
}
impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.exe());
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Runs the plain installer with these arguments: for silent installs, or when the animation cannot run.
pub fn plain(args: &[String]) -> i32 {
    let Ok(u) = Unpacked::new() else { return 1 };
    Command::new(u.exe()).args(args).status().ok().and_then(|s| s.code()).unwrap_or(1)
}

/// Share of the files the log says are in place.
fn share(log: &str) -> f32 {
    let total: usize = option_env!("SETUP_FILES").and_then(|n| n.parse().ok()).unwrap_or(942);
    log.matches("Dest filename:").count() as f32 / total.max(1) as f32
}

/// The memory limit in use, or the usual one.
pub fn memory() -> u32 {
    let saved = std::fs::read_to_string(crate::config::data_dir().join("config.json")).ok();
    let saved = saved.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()?.get("memory_limit")?.as_u64());
    saved.map_or(crate::config::LEAST_MEMORY, |m| (m.min(1 << 20) as u32).max(crate::config::LEAST_MEMORY))
}

/// The settings with another memory limit and everything else as it was. None if they cannot be read.
fn with_memory(settings: &str, mb: u32) -> Option<String> {
    let mut all: serde_json::Map<String, serde_json::Value> = serde_json::from_str(settings).ok()?;
    all.insert("memory_limit".into(), mb.into());
    serde_json::to_string_pretty(&all).ok()
}

fn save_memory(mb: u32) -> std::io::Result<()> {
    let dir = crate::config::data_dir();
    let path = dir.join("config.json");
    let old = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".into(),
        other => other?,
    };
    // Settings broken by hand are left for NightRust, which keeps a copy of them.
    let Some(new) = with_memory(&old, mb) else { return Ok(()) };
    std::fs::create_dir_all(&dir)?;
    let fresh = path.with_extension("json.new");
    std::fs::write(&fresh, new)?;
    std::fs::rename(&fresh, &path)
}

pub fn start(desktop: bool, folder: PathBuf, memory: u32) -> Arc<Mutex<Work>> {
    let work = Arc::new(Mutex::new(Work::default()));
    let w = work.clone();
    std::thread::spawn(move || {
        let r = run(desktop, &folder, memory, &w);
        w.lock().unwrap().result = Some(r);
    });
    work
}

fn run(desktop: bool, folder: &Path, memory: u32, work: &Mutex<Work>) -> Result<(), [String; 2]> {
    let fail = |e: std::io::Error| ["The installer could not start.".to_string(), e.to_string()];
    if !writable(folder) {
        return Err(["Windows does not allow installing in this folder:".into(), folder.display().to_string()]);
    }
    let mut u = Unpacked::new().map_err(fail)?;
    let log = u.dir.join("setup.log");
    let mut child = Command::new(u.exe())
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
        .raw_arg(format!("/LOG=\"{}\"", log.display()))
        .raw_arg(format!("/DIR=\"{}\"", folder.display()))
        .arg(if desktop { "/TASKS=desktopicon" } else { "/TASKS=" })
        .spawn()
        .map_err(fail)?;
    let code = loop {
        if let Some(s) = child.try_wait().map_err(fail)? {
            break s.code().unwrap_or(-1);
        }
        if let Ok(b) = std::fs::read(&log) {
            work.lock().unwrap().progress = share(&String::from_utf8_lossy(&b)).min(0.97);
        }
        std::thread::sleep(Duration::from_millis(120));
    };
    if code == 0 {
        // The old copy is closed by now, so it cannot write over this.
        return save_memory(memory).map_err(|e| ["Nightline is installed, but the memory limit was not saved:".into(), e.to_string()]);
    }
    u.keep = true;
    Err([format!("The installer stopped with code {code}. Details are in:"), log.display().to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nightrust_gets_its_own_folder() {
        assert_eq!(own_folder(Path::new("D:\\")), Path::new("D:\\nightrust"));
        assert_eq!(own_folder(Path::new("D:\\My apps")), Path::new("D:\\My apps\\nightrust"));
        assert_eq!(own_folder(Path::new("D:\\Nightrust")), Path::new("D:\\Nightrust"));
    }

    #[test]
    fn protected_and_missing_folders_are_refused() {
        assert!(writable(&std::env::temp_dir().join("not there\\nightrust")));
        assert!(!writable(Path::new("C:\\Windows\\System32\\nightrust")));
        assert!(!writable(Path::new("?:\\nightrust")));
    }

    #[test]
    fn only_the_memory_limit_changes() {
        let new = with_memory(r#"{"volume":0.5,"memory_limit":400,"other":[1]}"#, 650).unwrap();
        let v: serde_json::Value = serde_json::from_str(&new).unwrap();
        assert_eq!(v, serde_json::json!({"volume":0.5,"memory_limit":650,"other":[1]}));
        assert!(with_memory("{}", 400).is_some());
        assert!(with_memory("{broken", 400).is_none());
    }

    #[test]
    fn progress_follows_the_log() {
        assert_eq!(super::share(""), 0.0);
        let log = "2026-12-27 09:35:26.001   Dest filename: C:\\a\\b.js\r\n".repeat(471);
        let s = super::share(&log);
        assert!(s > 0.3 && s < 0.7, "{s}");
    }
}
