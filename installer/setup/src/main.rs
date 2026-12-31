//! NightRust's setup: an animated window around the silent Inno Setup installer.
//!
//! `--preview` plays the whole animation without installing. `--shot <out.bmp> <seconds>...` draws moments
//! of it into one picture. Arguments starting with `/` go to the inner installer, so `/VERYSILENT` works.
#![windows_subsystem = "windows"]
#[allow(dead_code)]
#[path = "../../../src/config.rs"]
mod config;
mod install;
#[allow(dead_code)]
#[path = "../../../src/motion.rs"]
mod motion;
#[allow(dead_code)]
#[path = "../../../src/painter.rs"]
mod painter;
mod show;
/// The painter asks this about lyrics; the setup only writes English.
mod styles {
    pub fn joined(_: &str) -> bool {
        false
    }
}

use painter::{Painter, wide};
use show::{H, Hit, Moon, Phase, Show, W};
use std::cell::{Cell, RefCell};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

#[derive(Clone, Copy, PartialEq)]
enum Event {
    Hit(Hit),
    Quit,
}
thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// Clickable areas in pixels; everywhere else drags the window.
    static HITS: RefCell<Vec<(Hit, RECT)>> = const { RefCell::new(Vec::new()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn hit(x: i32, y: i32) -> Option<Hit> {
    HITS.with_borrow(|h| h.iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|h| h.0))
}
fn push(e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let xy = || (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    unsafe {
        match msg {
            WM_NCHITTEST => {
                let mut p = POINT { x: xy().0, y: xy().1 };
                let _ = ScreenToClient(hwnd, &mut p);
                return LRESULT(if hit(p.x, p.y).is_some() { HTCLIENT } else { HTCAPTION } as isize);
            }
            // A double click on the background would otherwise maximise.
            WM_NCLBUTTONDBLCLK => return LRESULT(0),
            WM_LBUTTONUP => {
                if let Some(h) = hit(xy().0, xy().1) {
                    push(Event::Hit(h));
                }
            }
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                SetCursor(LoadCursorW(None, IDC_HAND).ok());
                return LRESULT(1);
            }
            WM_KEYDOWN if lp.0 & (1 << 30) == 0 => match VIRTUAL_KEY(wp.0 as u16) {
                VK_RETURN => push(Event::Hit(Hit::Main)),
                VK_SPACE => push(Event::Hit(Hit::Shortcut)),
                VK_F => push(Event::Hit(Hit::Folder)),
                VK_DOWN | VK_LEFT => push(Event::Hit(Hit::Less)),
                VK_UP | VK_RIGHT => push(Event::Hit(Hit::More)),
                VK_ESCAPE => push(Event::Quit),
                _ => {}
            },
            // Half an installation is worse than none, so closing waits until it is over.
            WM_CLOSE => {
                push(Event::Quit);
                return LRESULT(0);
            }
            WM_QUERYENDSESSION if BUSY.get() => return LRESULT(0),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn animations_off() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default());
    }
    !on.as_bool()
}

fn has_shortcut() -> bool {
    use windows::Win32::UI::Shell::*;
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) else { return false };
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
        // The shortcut was called NightRust before the app became Nightline.
        ["Nightline.lnk", "nightrust.lnk"].iter().any(|n| std::path::Path::new(&s).join(n).exists())
    }
}

/// Windows' own folder picker. It runs beside the animation, which keeps moving behind it.
fn pick_folder(owner: HWND, from: &Path) -> mpsc::Receiver<Option<PathBuf>> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    let (tx, rx) = mpsc::channel();
    let owner = owner.0 as isize;
    let from = install::existing(from).map(|p| wide(&p.display().to_string()));
    std::thread::spawn(move || {
        let pick = || -> windows::core::Result<PathBuf> {
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
                let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
                d.SetTitle(w!("Choose where to install Nightline"))?;
                d.SetOkButtonLabel(w!("Install here"))?;
                if let Some(f) = &from {
                    let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(f.as_ptr()), None)?;
                    d.SetFolder(&item)?;
                }
                d.Show(Some(HWND(owner as _)))?;
                let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_string().unwrap_or_default();
                CoTaskMemFree(Some(name.0.cast()));
                Ok(path.into())
            }
        };
        let _ = tx.send(pick().ok());
    });
    rx
}

fn window(preview: bool) -> Result<(), Box<dyn Error>> {
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        // Resource 1 is the icon put in by build.rs.
        let icon = LoadIconW(Some(module), PCWSTR(1 as _)).unwrap_or_default();
        let class = w!("nightrust-setup");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: class,
            ..Default::default()
        });
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = info.rcWork;
        let (rw, rh) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let k = (dx as f32 / 96.0).min(rw * 0.95 / W).min(rh * 0.95 / H).max(0.4);
        let (pw, ph) = ((W * k).round() as i32, (H * k).round() as i32);

        let mut painter = Painter::new()?;
        let moon = Moon::new(&painter)?;
        let title = if preview { w!("Nightline setup (preview)") } else { w!("Nightline setup") };
        let (x, y) = (r.left + (rw as i32 - pw) / 2, r.top + (rh as i32 - ph) / 2);
        let style = WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(WS_EX_APPWINDOW, class, title, style, x, y, pw, ph, None, None, Some(module), None)?;
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4);
        let surface = painter.surface(hwnd, pw as u32, ph as u32, false)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);

        let there = install::installed().filter(|_| !preview);
        let update = there.is_some();
        let mut s = Show::new(update, has_shortcut(), preview || install::has_webview2(), preview, animations_off() && !preview);
        if let Some(dir) = there.as_deref().and_then(Path::parent) {
            s.folder = dir.into();
        }
        let mut picking: Option<mpsc::Receiver<Option<PathBuf>>> = None;
        let mut work = None;
        let mut last = Instant::now();
        loop {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            // The preview presses Install by itself.
            if preview && picking.is_none() && s.phase == Phase::Welcome && s.age > 4.5 {
                push(Event::Hit(Hit::Main));
            }
            if let Some(answer) = picking.as_ref().and_then(|r| r.try_recv().ok()) {
                picking = None;
                if let Some(dir) = answer.map(|d| install::own_folder(&d)) {
                    s.refused = !install::writable(&dir);
                    if !s.refused {
                        s.folder = dir;
                    }
                }
                let _ = SetForegroundWindow(hwnd);
            }
            for e in EVENTS.take() {
                if picking.is_some() {
                    continue;
                }
                match (e, &s.phase) {
                    (_, Phase::Installing) => {}
                    (Event::Quit | Event::Hit(Hit::Close), _) => {
                        let _ = DestroyWindow(hwnd);
                        return Ok(());
                    }
                    (Event::Hit(Hit::Shortcut), Phase::Welcome) => s.shortcut = !s.shortcut,
                    (Event::Hit(Hit::Folder), Phase::Welcome) if !s.update => picking = Some(pick_folder(hwnd, &s.folder)),
                    (Event::Hit(h @ (Hit::Less | Hit::More)), Phase::Welcome) => s.memory = s.memory_after(h == Hit::More),
                    (Event::Hit(Hit::Shortcut | Hit::Folder | Hit::Less | Hit::More), _) => {}
                    (Event::Hit(Hit::Main), Phase::Done) if preview => {
                        let (shortcut, folder) = (s.shortcut, s.folder);
                        s = Show::new(false, shortcut, true, true, false);
                        s.folder = folder;
                    }
                    (Event::Hit(Hit::Main), Phase::Done) => {
                        if let Some(exe) = install::installed() {
                            std::process::Command::new(exe).spawn()?;
                        }
                        let _ = DestroyWindow(hwnd);
                        return Ok(());
                    }
                    (Event::Hit(Hit::Main), _) => {
                        work = (!preview).then(|| install::start(s.shortcut, s.folder.clone(), s.memory));
                        s.go(Phase::Installing);
                    }
                }
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let inside = WindowFromPoint(p) == hwnd;
            let _ = ScreenToClient(hwnd, &mut p);
            s.mouse = if inside { (p.x as f32 / k, p.y as f32 / k) } else { (-1.0, -1.0) };
            let dt = last.elapsed().as_secs_f32().min(0.05);
            last = Instant::now();
            match &work {
                Some(w) => s.step(dt, Some(&mut w.lock().unwrap())),
                None => s.step(dt, None),
            }
            BUSY.set(s.phase == Phase::Installing && !preview);
            let px = |v: f32| (v * k).round() as i32;
            HITS.set(
                s.hits()
                    .into_iter()
                    .map(|(h, r)| (h, RECT { left: px(r.left), top: px(r.top), right: px(r.right), bottom: px(r.bottom) }))
                    .collect(),
            );
            if IsIconic(hwnd).as_bool() {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            painter.begin(&surface.target);
            show::draw(&mut painter, &moon, k, &s);
            painter.end()?;
            let shown = surface.chain.Present(1, DXGI_PRESENT(0));
            shown.ok()?;
            // Hidden windows are not held to the display's pace.
            if shown != S_OK {
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    }
}

/// Plays the preview without a window and draws the given moments below each other, two per row.
fn shot(out: &str, times: &[f32]) -> Result<Vec<Phase>, Box<dyn Error>> {
    let mut painter = Painter::new()?;
    let moon = Moon::new(&painter)?;
    let (w, h) = (W as usize, H as usize);
    let rows = times.len().div_ceil(2);
    let mut sheet = vec![0u8; w * 2 * h * rows * 4];
    let mut s = Show::new(false, true, true, true, false);
    let mut phases = vec![];
    for (i, &t) in times.iter().enumerate() {
        while s.t < t {
            s.step(1.0 / 60.0, None);
            if s.phase == Phase::Welcome && s.age > 4.5 {
                s.go(Phase::Installing);
            }
        }
        let target = painter.offscreen(w as u32, h as u32)?;
        painter.begin(&target);
        show::draw(&mut painter, &moon, 1.0, &s);
        painter.end()?;
        let px = painter.read(&target)?;
        for y in 0..h {
            let to = ((i / 2 * h + y) * w * 2 + i % 2 * w) * 4;
            sheet[to..to + w * 4].copy_from_slice(&px[y * w * 4..][..w * 4]);
        }
        phases.push(s.phase.clone());
    }
    let mut bmp = b"BM".to_vec();
    for v in [54 + sheet.len() as u32, 0, 54, 40, w as u32 * 2, (-((h * rows) as i32)) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        bmp.extend(v.to_le_bytes());
    }
    bmp.extend(sheet);
    std::fs::write(out, bmp)?;
    Ok(phases)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if args.iter().any(|a| a.starts_with('/')) {
        std::process::exit(install::plain(&args));
    }
    if let [cmd, out, times @ ..] = &args[..]
        && cmd == "--shot"
    {
        let times: Vec<f32> = times.iter().filter_map(|t| t.parse().ok()).collect();
        std::process::exit(shot(out, &times).is_err() as i32);
    }
    let preview = args.iter().any(|a| a == "--preview");
    // One setup at a time: bring the open one forward.
    unsafe {
        if let Ok(open) = FindWindowW(w!("nightrust-setup"), None) {
            let _ = ShowWindow(open, SW_RESTORE);
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    if let Err(e) = window(preview) {
        if BUSY.get() || preview {
            let text = wide(&format!("The setup animation stopped: {e}"));
            unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Nightline setup"), MB_ICONINFORMATION) };
        } else {
            // No usable graphics: the ordinary installer still works.
            std::process::exit(install::plain(&[]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_animation_plays() {
        let out = std::env::temp_dir().join(format!("nightrust-setup-test-{}.bmp", std::process::id()));
        let phases = shot(out.to_str().unwrap(), &[3.0, 8.0, 25.0]).unwrap();
        let size = std::fs::metadata(&out).unwrap().len();
        std::fs::remove_file(&out).unwrap();
        assert!(phases == [Phase::Welcome, Phase::Installing, Phase::Done]);
        assert_eq!(size, 54 + 1800 * 1180 * 4);
    }

    #[test]
    fn a_failed_install_is_shown() {
        let mut s = Show::new(false, false, true, false, false);
        s.go(Phase::Installing);
        let why = [String::from("a"), String::from("b")];
        let mut w = install::Work { progress: 0.5, result: Some(Err(why.clone())) };
        s.step(0.02, Some(&mut w));
        assert!(s.phase == Phase::Failed(why));
        assert_eq!(s.at(W / 2.0, 447.0), Some(Hit::Main));
    }

    /// Really installs, so only run it with SETUP_INNER set to an installer with its own AppId and folder.
    #[test]
    #[ignore]
    fn installs_with_the_animation() {
        assert!(option_env!("SETUP_INNER").is_some(), "SETUP_INNER is not set");
        let folder = PathBuf::from(std::env::var_os("SETUP_FOLDER").expect("SETUP_FOLDER is not set"));
        let work = install::start(false, folder.clone(), install::memory());
        let mut s = Show::new(false, false, true, false, false);
        s.go(Phase::Installing);
        let (begun, mut seen) = (Instant::now(), vec![]);
        while s.phase == Phase::Installing && begun.elapsed().as_secs() < 90 {
            std::thread::sleep(Duration::from_millis(16));
            let mut w = work.lock().unwrap();
            seen.push(w.progress);
            s.step(0.016, Some(&mut w));
        }
        seen.dedup();
        println!("{:.1} s, progress {seen:?}", begun.elapsed().as_secs_f32());
        assert!(s.phase == Phase::Done);
        assert!(folder.join("nightrust.exe").exists());
    }

    #[test]
    fn the_memory_limit_never_goes_below_400() {
        let mut s = Show::new(false, false, true, false, false);
        s.memory = 450;
        for _ in 0..3 {
            s.memory = s.memory_after(false);
        }
        assert_eq!(s.memory, 400);
        s.memory = s.memory_after(true);
        assert_eq!(s.memory, 450);
        assert_eq!(s.at(W / 2.0 - 10.0, 527.0), Some(Hit::Less));
        assert_eq!(s.at(W / 2.0 + 100.0, 527.0), Some(Hit::More));
    }

    #[test]
    fn the_folder_can_only_be_changed_for_a_new_install() {
        let mut s = Show::new(false, false, true, false, false);
        assert_eq!(s.at(W / 2.0, 558.0), Some(Hit::Folder));
        s.update = true;
        assert_eq!(s.at(W / 2.0, 558.0), None);
    }
}
