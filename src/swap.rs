//! NightRust is installed twice: written in Rust and written in Blood. The settings switch between them.
//!
//! This program is always the one that is started. When Blood is chosen it opens that one and ends, so
//! shortcuts, starting with Windows and updates never need to know which is in use.
use crate::config::Config;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::*;

const BLOOD: &str = "nightrust-blood.exe";
/// How long the program written in Blood is watched after it was opened.
const WATCHED: Duration = Duration::from_secs(3);

fn blood() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(BLOOD))
}

/// Why Blood can't be chosen here, if it can't.
pub fn missing() -> Option<&'static str> {
    // Blood splits text with Windows' own icu.dll.
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    if !windows.join("System32").join("icu.dll").exists() {
        return Some("Blood needs Windows 10 version 1903 or later");
    }
    if blood().is_none_or(|b| !b.exists()) { Some("The Blood version is not installed") } else { None }
}

/// Starts NightRust again. It opens the version chosen in the saved settings once this one has ended.
pub fn restart() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let start = |flags| Command::new(&exe).args(["--after", &std::process::id().to_string()]).creation_flags(flags).spawn();
    // Outside the group whose memory is limited, or every switch would put a group inside the last one.
    crate::limit::let_go(true);
    let new = start(CREATE_BREAKAWAY_FROM_JOB.0).or_else(|_| start(0));
    crate::limit::let_go(false);
    new.map(|_| ())
}

/// Splits `--after <process>` off the arguments.
fn split(args: Vec<String>) -> (Vec<String>, Option<u32>) {
    match args.iter().position(|a| a == "--after") {
        Some(n) => {
            let id = args.get(n + 1).and_then(|id| id.parse().ok());
            (args.into_iter().enumerate().filter(|(i, _)| *i != n && *i != n + 1).map(|(_, a)| a).collect(), id)
        }
        None => (args, None),
    }
}

/// Waits for the NightRust that started this one, which still saves and closes its web view.
pub fn wait(args: Vec<String>) -> Vec<String> {
    let (args, id) = split(args);
    if let Some(id) = id {
        unsafe {
            if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) {
                WaitForSingleObject(p, 10_000);
                let _ = CloseHandle(p);
            }
        }
    }
    args
}

/// Whether a program that was just opened keeps running, or ended as it should.
fn stays(mut p: Child, watched: Duration) -> bool {
    let since = Instant::now();
    while since.elapsed() < watched {
        match p.try_wait() {
            Ok(Some(code)) => return code.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return true,
        }
    }
    true
}

/// Opens the program written in Blood when it is chosen. True when that worked and this one can end.
/// Otherwise the choice goes back to Rust.
pub fn handed_over(cfg: &mut Config, args: &[String]) -> bool {
    if !cfg.blood {
        return false;
    }
    let opened = missing().is_none()
        && blood().is_some_and(|b| Command::new(b).args(args).spawn().is_ok_and(|p| stays(p, WATCHED)));
    if !opened {
        cfg.blood = false;
        cfg.save();
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_to_wait_for_is_split_off() {
        let args = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(split(args(&["--background"])), (args(&["--background"]), None));
        assert_eq!(split(args(&["--after", "12", "--background"])), (args(&["--background"]), Some(12)));
        assert_eq!(split(args(&["--after"])), (args(&[]), None));
        assert_eq!(wait(args(&["--after", "4294967295", "x"])), args(&["x"]));
    }

    #[test]
    fn a_program_that_fails_at_once_is_noticed() {
        let run = |line: &str| Command::new("cmd").args(["/c", line]).spawn().unwrap();
        let soon = Duration::from_secs(5);
        assert!(!stays(run("exit 3"), soon));
        assert!(stays(run("exit 0"), soon));
        assert!(stays(run("ping -n 3 127.0.0.1 >nul"), Duration::from_millis(200)));
    }
}
