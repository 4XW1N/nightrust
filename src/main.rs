#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! NightRust: word-by-word lyrics, edge glow and a night screen for whatever Windows is playing.
mod artwork;
mod beat;
mod config;
mod direct;
mod icons;
mod keys;
mod library;
mod limit;
mod look;
mod lyrics;
mod media;
mod menu;
mod motion;
mod music;
mod package;
mod painter;
mod panel;
mod reveal;
mod scene;
mod session;
mod shot;
mod styles;
mod swap;
mod update;
mod web;

use config::{Config, Palette, Service, Style};
use library::{Ask, Library, Thumbs};
use lyrics::{DEMO_LEN, Song};
use painter::{Painter, Surface, wide};
use reveal::Reveal;
use panel::{Action, Info, Panel};
use scene::{Button, CoverArt};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use styles::View;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const WM_TRAY: u32 = WM_APP + 1;
/// Sent by a second launch to the running one.
const WM_OPEN: u32 = WM_APP + 2;
/// A media key, sent by `keys`.
const WM_MEDIA: u32 = WM_APP + 3;

const KEY_LYRICS: usize = 1;
const KEY_NIGHT: usize = 2;
const KEY_PLAYER: usize = 3;
const KEY_STYLE: usize = 4;
const CMD_OPEN: usize = 10;
const CMD_GLOW: usize = 11;
const CMD_QUIT: usize = 12;

/// The settings previews are drawn this often; every display refresh would cost several times more.
const PANEL_FRAME: Duration = Duration::from_millis(48);
/// The previews move with the music, but more slowly while the mouse is elsewhere.
const PANEL_ASIDE: Duration = Duration::from_millis(120);
/// How long Spotify's hidden page stays open without anything to do.
const REST: Duration = Duration::from_secs(1);
/// With nothing playing and the mouse elsewhere the previews stand still, so a rare redraw is enough.
const PANEL_IDLE: Duration = Duration::from_millis(250);
/// The library changes little by itself; clicks and arriving songs redraw it at once.
const LIBRARY_FRAME: Duration = Duration::from_millis(250);
const DAY: Duration = Duration::from_secs(24 * 3600);
const CURSOR_REST: Duration = Duration::from_millis(2500);
/// The least time between redraws of the library, and between passes, while the mouse moves.
const MOUSE_FRAME: Duration = Duration::from_millis(15);
const MOUSE_PASS: Duration = Duration::from_millis(8);
/// The edge glow shows for this long after a settings change, even with nothing playing.
const GLOW_PREVIEW: Duration = Duration::from_secs(3);
/// Smallest useful size of the window, in logical pixels.
const MIN_SIZE: (f32, f32) = (panel::W + 420.0, 460.0);
const CMD_STYLE0: usize = 100;

// The window procedure only records what happened; the main loop acts on it, so no handler can
// re-enter the app while it is drawing.
enum Event {
    Command(usize),
    TrayMenu,
    Escape,
    Space,
    Click(f32, f32),
    /// The left button is up again, over the full-screen scenes.
    Drop,
    /// Any other key there.
    Shortcut(u16),
    /// These four are for the settings and the library.
    Mouse(Kind, f32, f32),
    Press(Kind, bool),
    /// The right button, in the library.
    Menu,
    Wheel(Kind, f32),
    Resized(Kind),
    /// Typed into the library.
    Char(u16),
    Key(u16),
    /// The code from `keys`, and for a jump the place in milliseconds.
    MediaKey(usize, isize),
    WindowClose,
    WindowShown(bool),
    Web(web::Notice),
    DisplaysChanged,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Overlay,
    /// The window itself, with the music player and the settings column inside it.
    Main,
    Panel,
    /// Our own view of YouTube Music, in the place of the web page.
    Library,
}
thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static MAIN_HWND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static PANEL_HWND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static LIBRARY_HWND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// The logo reveal covers the window: a click or key ends it and does nothing else.
    static REVEALING: Cell<bool> = const { Cell::new(false) };
    /// The key that ended it is still held down.
    static HELD: Cell<bool> = const { Cell::new(false) };
    /// Where the window was before a video went full screen.
    /// The full-screen scenes hide the cursor.
    static NO_CURSOR: Cell<bool> = const { Cell::new(false) };
    static BEFORE_FULL: Cell<Option<WINDOWPLACEMENT>> = const { Cell::new(None) };
}
fn push(e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
}

/// Whether a message only ends the logo reveal, so nothing under it may see it.
fn ends_reveal(m: &MSG) -> bool {
    let main = MAIN_HWND.get();
    if main.is_invalid() || m.hwnd != main && !unsafe { IsChild(main, m.hwnd).as_bool() } {
        return false;
    }
    match m.message {
        // Keys for the volume and the music still work.
        WM_KEYDOWN if (VK_BROWSER_BACK.0..=VK_LAUNCH_APP2.0).contains(&(m.wParam.0 as u16)) => false,
        WM_KEYDOWN => {
            let again = m.lParam.0 & 1 << 30 != 0;
            HELD.set(REVEALING.get() || again && HELD.get());
            HELD.get()
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEWHEEL => REVEALING.get(),
        _ => false,
    }
}

/// The windows of a visible page belong to another process, so clicks are kept from them here.
fn shield(main: HWND, on: bool) {
    unsafe {
        let mut next = GetWindow(main, GW_CHILD);
        while let Ok(h) = next {
            if h != PANEL_HWND.get() && h != LIBRARY_HWND.get() && IsWindowEnabled(h).as_bool() == on {
                let _ = EnableWindow(h, !on);
            }
            next = GetWindow(h, GW_HWNDNEXT);
        }
    }
}

/// For the backdrop, which only has to be black.
extern "system" fn plain(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let kind = if PANEL_HWND.get() == hwnd {
        Kind::Panel
    } else if LIBRARY_HWND.get() == hwnd {
        Kind::Library
    } else if MAIN_HWND.get() == hwnd {
        Kind::Main
    } else {
        Kind::Overlay
    };
    let drawn = matches!(kind, Kind::Panel | Kind::Library);
    let (x, y) = ((lp.0 & 0xffff) as i16 as f32, ((lp.0 >> 16) & 0xffff) as i16 as f32);
    unsafe {
        match msg {
            WM_CLOSE if kind == Kind::Main => push(Event::WindowClose),
            WM_CLOSE => push(Event::Escape), // Alt+F4 on the night screen
            WM_HOTKEY => push(Event::Command(wp.0)),
            WM_OPEN => push(Event::Command(CMD_OPEN)),
            WM_TRAY => match lp.0 as u32 {
                WM_LBUTTONUP => push(Event::Command(CMD_OPEN)),
                WM_RBUTTONUP => push(Event::TrayMenu),
                _ => {}
            },
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize && kind == Kind::Overlay => push(Event::Escape),
            WM_KEYDOWN if wp.0 == VK_SPACE.0 as usize && kind == Kind::Overlay => push(Event::Space),
            WM_KEYDOWN if kind == Kind::Overlay => push(Event::Shortcut(wp.0 as u16)),
            WM_LBUTTONDOWN if drawn => {
                if kind == Kind::Library {
                    let _ = SetFocus(Some(hwnd));
                }
                SetCapture(hwnd);
                push(Event::Mouse(kind, x, y));
                push(Event::Press(kind, true));
            }
            WM_RBUTTONDOWN if kind == Kind::Library => {
                let _ = SetFocus(Some(hwnd));
                push(Event::Mouse(kind, x, y));
                push(Event::Menu);
            }
            WM_LBUTTONUP if drawn => {
                let _ = ReleaseCapture();
                push(Event::Press(kind, false));
            }
            WM_CAPTURECHANGED if drawn => push(Event::Press(kind, false)),
            WM_MOUSEMOVE if drawn => push(Event::Mouse(kind, x, y)),
            WM_MOUSEWHEEL if drawn => push(Event::Wheel(kind, (wp.0 >> 16) as i16 as f32 / 120.0 * 90.0)),
            WM_CHAR if kind == Kind::Library => push(Event::Char(wp.0 as u16)),
            WM_KEYDOWN if kind == Kind::Library => push(Event::Key(wp.0 as u16)),
            WM_MEDIA => push(Event::MediaKey(wp.0, lp.0)),
            WM_LBUTTONDOWN if kind == Kind::Overlay => {
                SetCapture(hwnd);
                push(Event::Click(x, y));
            }
            WM_LBUTTONUP if kind == Kind::Overlay => {
                let _ = ReleaseCapture();
                push(Event::Drop);
            }
            WM_CAPTURECHANGED if kind == Kind::Overlay => push(Event::Drop),
            WM_SIZE if kind == Kind::Main => {
                let shown = wp.0 as u32 != SIZE_MINIMIZED;
                if shown {
                    layout(hwnd);
                }
                push(Event::WindowShown(shown));
            }
            WM_SIZE if drawn => push(Event::Resized(kind)),
            WM_MOVE if kind == Kind::Main => web::moved(),
            // The page must not get the key that ends the reveal.
            WM_SETFOCUS if kind == Kind::Main && REVEALING.get() => {}
            WM_SETFOCUS if kind == Kind::Main => {
                if !web::built_in() || web::signing_in() {
                    web::focus();
                } else {
                    let _ = SetFocus(Some(LIBRARY_HWND.get()));
                }
            }
            WM_GETMINMAXINFO if kind == Kind::Main => {
                let k = GetDpiForWindow(hwnd) as f32 / 96.0;
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT { x: (MIN_SIZE.0 * k) as i32, y: (MIN_SIZE.1 * k) as i32 };
            }
            // Windows asks on every movement. Leaving this to the default would bring the arrow back each time.
            WM_SETCURSOR if kind == Kind::Overlay && NO_CURSOR.get() => {
                SetCursor(None);
                return LRESULT(1);
            }
            WM_DISPLAYCHANGE => push(Event::DisplaysChanged),
            WM_DPICHANGED if kind == Kind::Main => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_ERASEBKGND if kind != Kind::Main => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

/// The player fills the window up to the settings column, or all of it during a full-screen video.
fn layout(hwnd: HWND) {
    unsafe {
        let mut c = RECT::default();
        let _ = GetClientRect(hwnd, &mut c);
        let full = BEFORE_FULL.get().is_some();
        let column = if full { 0 } else { (panel::W * GetDpiForWindow(hwnd) as f32 / 96.0) as i32 };
        let split = (c.right - column).max(0);
        let panel = PANEL_HWND.get();
        if !panel.is_invalid() {
            let _ = ShowWindow(panel, if full { SW_HIDE } else { SW_SHOWNA });
            if !full {
                let _ = SetWindowPos(panel, None, split, 0, column, c.bottom, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        let library = LIBRARY_HWND.get();
        let ours = web::built_in();
        // Signing in happens on Google's own page, under a strip with the way back.
        let bar = if web::signing_in() { (library::STRIP * GetDpiForWindow(hwnd) as f32 / 96.0) as i32 } else { 0 };
        if !library.is_invalid() {
            let _ = ShowWindow(library, if ours && !full { SW_SHOWNA } else { SW_HIDE });
            if ours {
                let _ = SetWindowPos(library, None, 0, 0, split, if bar > 0 { bar } else { c.bottom }, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        web::fit(if ours && bar == 0 && web::chosen() == Service::Spotify {
            // Never seen either, but songs are read from the page, so it needs its full layout.
            RECT { left: 0, top: 0, right: split, bottom: c.bottom }
        } else if ours && bar == 0 {
            // Never seen, but YouTube's player wants at least this much room.
            RECT { left: 0, top: 0, right: 256, bottom: 200 }
        } else {
            RECT { left: 0, top: bar, right: split, bottom: c.bottom }
        });
    }
}

const WINDOW_STYLE_NORMAL: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0);

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(hwnd, &mut wp) }.ok().map(|_| wp)
}

fn set_full_screen(hwnd: HWND, on: bool) {
    unsafe {
        if on && BEFORE_FULL.get().is_none() {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let known = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool();
            let Some(wp) = placement(hwnd).filter(|_| known) else { return };
            BEFORE_FULL.set(Some(wp));
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
        } else if !on && let Some(wp) = BEFORE_FULL.take() {
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WINDOW_STYLE_NORMAL | WS_VISIBLE).0 as isize);
            let _ = SetWindowPlacement(hwnd, &wp);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }
        layout(hwnd);
    }
}

/// Where the window was last time.
#[derive(serde::Serialize, serde::Deserialize)]
struct Place {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
}
impl Place {
    fn load() -> Option<Place> {
        let p: Place = serde_json::from_slice(&std::fs::read(config::data_dir().join("window.json")).ok()?).ok()?;
        let r = RECT { left: p.left, top: p.top, right: p.right, bottom: p.bottom };
        // Ignore a place on a display that is no longer connected.
        let seen = unsafe { !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() };
        (seen && r.right - r.left > 200 && r.bottom - r.top > 200).then_some(p)
    }
    fn save(hwnd: HWND) {
        let Some(wp) = BEFORE_FULL.get().or_else(|| placement(hwnd)) else { return };
        let r = wp.rcNormalPosition;
        let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || wp.flags.contains(WPF_RESTORETOMAXIMIZED);
        let p = Place { left: r.left, top: r.top, right: r.right, bottom: r.bottom, maximized };
        let _ = std::fs::create_dir_all(config::data_dir());
        if let Ok(json) = serde_json::to_vec(&p) {
            let _ = std::fs::write(config::data_dir().join("window.json"), json);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// Click-through layer over normal windows.
    Desktop,
    Night,
    Player,
}

/// The player has buttons, so there the cursor comes back when the mouse moves.
fn no_cursor(mode: Mode, still: Duration) -> bool {
    match mode {
        Mode::Night => true,
        Mode::Player => still > CURSOR_REST,
        Mode::Desktop => false,
    }
}

/// How many refreshes each picture of the overlay stays up. A full-screen window redrawn 240 times a
/// second keeps slower graphics chips so busy that the mouse stutters.
fn refreshes(hz: u32) -> u32 {
    // 59.94 Hz and its multiples are reported rounded down.
    ((hz + 1) / 60).clamp(1, 4)
}

fn refresh_rate(display: RECT) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe {
        let m = MonitorFromRect(&display, MONITOR_DEFAULTTONEAREST);
        let known = GetMonitorInfoW(m, (&raw mut info).cast()).as_bool()
            && EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        if known { mode.dmDisplayFrequency } else { 60 }
    }
}

fn monitors() -> Vec<RECT> {
    extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> windows::core::BOOL {
        unsafe { (*(out.0 as *mut Vec<RECT>)).push(*r) };
        true.into()
    }
    let mut v: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    // Primary first, then left to right.
    v.sort_by_key(|r| ((r.left, r.top) != (0, 0), r.left, r.top));
    v
}

/// Whether a film, game or presentation fills the display in front of everything else.
fn full_screen_in_front() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        let (mut r, mut class) = (RECT::default(), [0u16; 32]);
        let n = GetClassNameW(hwnd, &mut class) as usize;
        // The desktop itself also fills the display.
        if hwnd.is_invalid() || ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&class[..n]).as_str()) {
            return false;
        }
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let known = GetWindowRect(hwnd, &mut r).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool();
        let m = mi.rcMonitor;
        // Maximised windows keep their title bar style; full-screen ones drop it.
        let bare = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0;
        known && bare && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// A crescent in the default colours.
fn make_icon() -> Result<HICON> {
    const N: i32 = 32;
    let mut px = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let disc = (14.0 - (fx - 15.5).hypot(fy - 16.5)).clamp(0.0, 1.0);
            let bite = (11.5 - (fx - 21.0).hypot(fy - 11.5)).clamp(0.0, 1.0);
            let a = disc * (1.0 - bite);
            px.extend([(0x9A as f32) as u8, 0x8C, 0xF5, (a * 255.0) as u8]);
        }
    }
    let mask = [0u8; (N * N / 8) as usize];
    unsafe { CreateIcon(None, N, N, 1, 32, mask.as_ptr(), px.as_ptr()) }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("nightrust"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}
fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("nightrust"));
        } else if let Ok(exe) = std::env::current_exe() {
            let v = wide(&format!("\"{}\" --background", exe.display()));
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                w!("nightrust"),
                REG_SZ.0,
                Some(v.as_ptr().cast()),
                (v.len() * 2) as u32,
            );
        }
    }
}

/// Peak level of the default output, smoothed for the glow.
struct Meter {
    meter: Option<IAudioMeterInformation>,
    opened: Instant,
    level: f32,
}
impl Meter {
    fn open() -> Option<IAudioMeterInformation> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            e.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()
        }
    }
    fn read(&mut self, dt: f32) -> f32 {
        // Reopen now and then to follow a change of output device.
        if self.opened.elapsed() > Duration::from_secs(5) {
            self.meter = Meter::open();
            self.opened = Instant::now();
        }
        let peak = self.meter.as_ref().and_then(|m| unsafe { m.GetPeakValue().ok() }).unwrap_or(0.0);
        let rate = if peak > self.level { 18.0 } else { 3.5 };
        self.level += (peak - self.level) * (rate * dt).min(1.0);
        self.level
    }
}

/// Smooth song time between the player's sparse reports.
struct Clock {
    t: f32,
    at: Instant,
}
impl Clock {
    fn tick(&mut self, s: &media::State) -> f32 {
        let now = Instant::now();
        let dt = now.duration_since(self.at).as_secs_f32();
        self.at = now;
        let run = if s.playing { 1.0 } else { 0.0 };
        let truth = s.position + s.at.elapsed().as_secs_f32() * run;
        self.t += dt * run;
        let off = truth - self.t;
        // Jump on seeks, otherwise ease so small corrections are invisible. While paused, hold still.
        self.t += if off.abs() > 0.4 { off } else { off * (dt * 2.0).min(1.0) * run };
        self.t
    }
}

/// Closing the window only hides it, so the music plays on.
struct Window {
    main: HWND,
    panel: HWND,
    /// Neither closed to the tray nor minimised.
    shown: bool,
    /// Whether the music player is drawing.
    drawing: bool,
    /// Colour of the window's border.
    border: u32,
    surface: Option<Surface>,
    scale: f32,
    ui: Panel,
    library: HWND,
    library_surface: Option<Surface>,
    library_ui: Library,
    library_drawn: Option<Instant>,
    /// Something was pointed at, clicked or typed since.
    library_dirty: bool,
}

impl Window {
    /// Mouse state of the settings or the library, which it also marks for redrawing.
    fn input(&mut self, kind: Kind) -> &mut panel::Input {
        if kind == Kind::Library {
            self.library_dirty = true;
            return &mut self.library_ui.input;
        }
        &mut self.ui.input
    }
}

struct App {
    cfg: Config,
    media: media::Media,
    /// The built-in YouTube Music player.
    player: music::Player,
    /// Answers lists without Spotify's page, while chosen and signed in.
    direct: Option<direct::Direct>,
    thumbs: Thumbs,
    keys: Option<keys::Keys>,
    update: update::Shared,
    update_checked: Option<Instant>,
    p: Painter,
    overlay: HWND,
    /// Solid black right behind the overlay while a full-screen scene hides the desktop.
    backdrop: HWND,
    backdrop_shown: bool,
    /// None only while being replaced: a window can have just one swap chain at a time.
    surface: Option<Surface>,
    size: (f32, f32),
    origin: (i32, i32),
    mouse_at: (f32, f32),
    mouse_moved: Instant,
    /// Refreshes of the display per picture of the overlay.
    interval: u32,
    visible: bool,
    mode: Mode,
    /// 0..1 fade of the full-screen scenes.
    curtain: f32,
    /// How far the player cover is dimmed behind lyrics.
    veil: f32,
    mode_since: Instant,
    /// Where the progress bar of the full-screen player is being dragged to, in seconds.
    scrub: Option<f32>,
    /// Input tick count when the night screen last closed, so idling does not reopen it at once.
    snooze: u32,
    /// `REST`, or the seconds in NIGHTRUST_REST for trying it out.
    rest: Duration,
    window: Option<Window>,
    /// This launch plays the logo reveal once the window is there.
    launch: bool,
    reveal: Option<(Reveal, Option<Surface>)>,
    /// When the music player last stopped by itself.
    web_stopped: Option<Instant>,
    /// Signing in or out, waiting for the closed page to open.
    asking: Option<Ask>,
    tweaked: Option<Instant>,
    demo_t: f32,
    icon: HICON,
    clock: Clock,
    meter: Meter,
    ear: beat::Ear,
    pulse: look::Pulse,
    palette: Palette,
    cover: Option<(usize, CoverArt)>,
    demo: Song,
    last: Instant,
    panel_drawn: Option<Instant>,
    awake: bool,
    autostart: bool,
    quit: bool,
    /// Why the Blood version cannot be chosen, shown under its switch.
    no_blood: Option<&'static str>,
}

fn create_window(class: PCWSTR, title: PCWSTR, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, parent: Option<HWND>, r: RECT) -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        CreateWindowExW(ex, class, title, style, r.left, r.top, r.right - r.left, r.bottom - r.top, parent, None, Some(inst.into()), None)
    }
}

const OVERLAY_BASE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOREDIRECTIONBITMAP.0);
const OVERLAY_THROUGH: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0);

impl App {
    fn new(cfg: Config) -> Result<App> {
        unsafe {
            let icon = make_icon()?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: GetModuleHandleW(None)?.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: icon,
                lpszClassName: w!("nightrust"),
                ..Default::default()
            };
            RegisterClassW(&class);
            // Its own class name: the media watcher looks for it to recognise our player.
            RegisterClassW(&WNDCLASSW {
                lpszClassName: w!("nightrust-window"),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..class
            });
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(plain),
                lpszClassName: w!("nightrust-backdrop"),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..class
            });
            let all = monitors();
            let r = all.get(cfg.display).or(all.first()).copied().unwrap_or(RECT { left: 0, top: 0, right: 1280, bottom: 720 });
            let overlay =
                create_window(w!("nightrust"), w!("nightrust overlay"), OVERLAY_BASE | OVERLAY_THROUGH, WS_POPUP, None, r)?;
            SetLayeredWindowAttributes(overlay, COLORREF(0), 255, LWA_ALPHA)?;
            // Owned by a window that is never shown, which keeps it off the taskbar. It isn't a tool window
            // itself, because live wallpapers don't pause for those.
            let owner = create_window(w!("STATIC"), w!(""), WS_EX_TOOLWINDOW, WS_POPUP, None, RECT::default())?;
            let backdrop = create_window(w!("nightrust-backdrop"), w!("NightRust"), WS_EX_TOPMOST, WS_POPUP, Some(owner), r)?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let p = Painter::new()?;
            let surface = Some(p.surface(overlay, w as u32, h as u32, true)?);

            let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            for (id, key) in [(KEY_LYRICS, 'L'), (KEY_NIGHT, 'N'), (KEY_PLAYER, 'P'), (KEY_STYLE, 'S')] {
                // Another program may own the combination; the tray menu still works.
                let _ = RegisterHotKey(Some(overlay), id as i32, mods, key as u32);
            }
            let media = media::start(cfg.follow_others);
            let mut player = music::Player::of(cfg.service, cfg.volume);
            (player.shuffle, player.repeat, player.minutes) = (cfg.shuffle, cfg.repeat, cfg.sleep_minutes);
            let mut app = App {
                palette: cfg.palette(),
                player,
                direct: None,
                thumbs: Thumbs::new(),
                keys: keys::Keys::new(overlay, WM_MEDIA).ok(),
                update: Arc::new(std::sync::Mutex::new(update::State::Unknown)),
                update_checked: None,
                cfg,
                media,
                p,
                overlay,
                backdrop,
                backdrop_shown: false,
                surface,
                size: (w as f32, h as f32),
                origin: (r.left, r.top),
                mouse_at: (0.0, 0.0),
                mouse_moved: Instant::now(),
                interval: refreshes(refresh_rate(r)),
                visible: false,
                mode: Mode::Desktop,
                curtain: 0.0,
                veil: 0.0,
                mode_since: Instant::now(),
                snooze: 0,
                rest: std::env::var("NIGHTRUST_REST").ok().and_then(|t| t.parse().ok()).map_or(REST, Duration::from_secs),
                window: None,
                launch: false,
                reveal: None,
                web_stopped: None,
                asking: None,
                tweaked: None,
                scrub: None,
                // Mid-line, so the previews are never blank at first.
                demo_t: 6.0,
                icon,
                clock: Clock { t: 0.0, at: Instant::now() },
                meter: Meter { meter: Meter::open(), opened: Instant::now(), level: 0.0 },
                ear: beat::Ear::new(),
                pulse: look::Pulse::default(),
                cover: None,
                demo: Song::demo(),
                last: Instant::now(),
                panel_drawn: None,
                awake: false,
                autostart: autostart(),
                quit: false,
                no_blood: None,
            };
            app.tray(NIM_ADD);
            Ok(app)
        }
    }

    fn tray(&mut self, op: NOTIFY_ICON_MESSAGE) {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.overlay,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        for (to, from) in d.szTip.iter_mut().zip("NightRust".encode_utf16()) {
            *to = from;
        }
        unsafe {
            let _ = Shell_NotifyIconW(op, &d);
        }
    }

    fn tray_menu(&mut self) {
        unsafe {
            let (Ok(menu), Ok(sub)) = (CreatePopupMenu(), CreatePopupMenu()) else { return };
            let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
            for (i, s) in Style::ALL.iter().enumerate() {
                let _ = AppendMenuW(sub, check(*s == self.cfg.style), CMD_STYLE0 + i, PCWSTR(wide(s.name()).as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, w!("Open NightRust"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, KEY_NIGHT, w!("Night screen\tCtrl+Alt+N"));
            let _ = AppendMenuW(menu, MF_STRING, KEY_PLAYER, w!("Full-screen player\tCtrl+Alt+P"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, check(self.cfg.show_lyrics), KEY_LYRICS, w!("Lyrics on desktop\tCtrl+Alt+L"));
            let _ = AppendMenuW(menu, check(self.cfg.show_glow), CMD_GLOW, w!("Edge glow"));
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Style"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Without focus the menu would not close when clicking elsewhere.
            let _ = SetForegroundWindow(self.overlay);
            let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, at.x, at.y, None, self.overlay, None);
            let _ = DestroyMenu(menu);
            if id.0 != 0 {
                self.command(id.0 as usize);
            }
        }
    }

    fn command(&mut self, id: usize) {
        match id {
            KEY_LYRICS => self.cfg.show_lyrics = !self.cfg.show_lyrics,
            CMD_GLOW => self.cfg.show_glow = !self.cfg.show_glow,
            KEY_NIGHT => return self.set_mode(if self.mode == Mode::Night { Mode::Desktop } else { Mode::Night }),
            KEY_PLAYER => return self.set_mode(if self.mode == Mode::Player { Mode::Desktop } else { Mode::Player }),
            KEY_STYLE => {
                let at = Style::ALL.iter().position(|s| *s == self.cfg.style).unwrap_or(0);
                self.cfg.style = Style::ALL[(at + 1) % Style::ALL.len()];
            }
            CMD_OPEN => {
                if let Err(e) = self.open_window() {
                    eprintln!("window: {e}");
                }
                return;
            }
            CMD_QUIT => {
                self.quit = true;
                return;
            }
            n if (CMD_STYLE0..CMD_STYLE0 + Style::ALL.len()).contains(&n) => self.cfg.style = Style::ALL[n - CMD_STYLE0],
            _ => return,
        }
        self.cfg.save();
    }

    fn set_mode(&mut self, mode: Mode) {
        if mode == self.mode {
            return;
        }
        if self.mode == Mode::Desktop {
            self.curtain = 0.0;
        }
        (self.mode, self.scrub) = (mode, None);
        self.mode_since = Instant::now();
        self.mouse_moved = Instant::now();
        unsafe {
            if mode == Mode::Desktop {
                self.snooze = GetTickCount();
                SetWindowLongPtrW(self.overlay, GWL_EXSTYLE, (OVERLAY_BASE | OVERLAY_THROUGH).0 as isize);
                let _ = SetLayeredWindowAttributes(self.overlay, COLORREF(0), 255, LWA_ALPHA);
            } else {
                SetWindowLongPtrW(self.overlay, GWL_EXSTYLE, OVERLAY_BASE.0 as isize);
                self.show(true);
                let _ = SetForegroundWindow(self.overlay);
                let _ = SetFocus(Some(self.overlay));
            }
        }
    }

    fn show(&mut self, on: bool) {
        if on != self.visible {
            self.visible = on;
            unsafe {
                let _ = ShowWindow(self.overlay, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
            if !on && !self.window.as_ref().is_some_and(|w| w.shown) {
                self.p.trim();
            }
        }
    }

    /// The overlay is see-through to Windows even where it is black, so a live wallpaper behind it kept
    /// playing and could come out in front. An opaque window in between really covers it.
    fn back(&mut self, on: bool) {
        if on == self.backdrop_shown {
            return;
        }
        self.backdrop_shown = on;
        unsafe {
            if on {
                let (x, y, w, h) = (self.origin.0, self.origin.1, self.size.0 as i32, self.size.1 as i32);
                let _ = SetWindowPos(self.overlay, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = SetWindowPos(self.backdrop, Some(self.overlay), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else {
                let _ = ShowWindow(self.backdrop, SW_HIDE);
            }
        }
    }

    /// (Re)creates the overlay's swap chain to fit its display.
    fn place(&mut self) -> Result<()> {
        let all = monitors();
        let Some(r) = all.get(self.cfg.display).or(all.first()) else { return Ok(()) };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        unsafe {
            SetWindowPos(self.overlay, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_NOACTIVATE)?;
        }
        self.origin = (r.left, r.top);
        self.size = (w as f32, h as f32);
        // The next frame puts it back at the new place.
        self.back(false);
        self.interval = refreshes(refresh_rate(*r));
        self.surface = None;
        self.p.flush();
        self.surface = Some(self.p.surface(self.overlay, w as u32, h as u32, true)?);
        Ok(())
    }

    fn open_window(&mut self) -> Result<()> {
        if self.window.is_none() {
            self.create_window()?;
        } else if let Some(w) = &self.window {
            unsafe {
                // Restoring a maximised window would shrink it, so only a minimised one is restored.
                let _ = ShowWindow(w.main, if IsIconic(w.main).as_bool() { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(w.main);
            }
        }
        self.start_page();
        self.window_shown(true);
        Ok(())
    }

    /// Opens the service's page, unless Spotify's can stay closed because its lists come directly.
    fn start_page(&mut self) {
        if !(self.cfg.spotify_built_in && self.cfg.spotify_direct) {
            session::forget();
        }
        if self.cfg.direct() && !web::is_open() {
            if self.direct.is_none() && let Some((cookie, zone)) = session::load() {
                self.player.zone = zone.clone();
                self.direct = Some(direct::Direct::new(cookie, zone));
            }
            if self.direct.is_some() {
                // A song that should be playing opens the page right after this.
                self.player.rest();
                web::choose(self.cfg.service, true);
                if let Some(w) = &self.window {
                    layout(w.main);
                }
                return;
            }
        }
        self.open_web();
    }
    fn open_web(&mut self) {
        self.player.asleep = false;
        if let Some(w) = &self.window {
            web::open(w.main, self.cfg.service, self.cfg.built_in(), self.cfg.blocks(), |n| push(Event::Web(n)));
            layout(w.main);
        }
    }
    /// Starts the engine over, which changes of service and ad blocking need.
    fn reopen_web(&mut self) {
        self.end_direct();
        if self.cfg.built_in() && self.cfg.service == self.player.service {
            self.player.stopped();
        } else {
            self.player.clear(self.cfg.service);
        }
        web::close();
        self.start_page();
    }

    /// To whatever is playing.
    fn media_command(&mut self, c: media::Command) {
        if self.media.state.lock().unwrap().own {
            self.player.command(c);
        } else {
            let _ = self.media.commands.send(c);
        }
    }

    /// Jumps in the song, whoever plays it.
    fn seek_to(&mut self, to: f32) {
        {
            // On show at once, before the player says so itself.
            let mut s = self.media.state.lock().unwrap();
            if !s.seeks {
                return;
            }
            (s.position, s.at) = (to, Instant::now());
        }
        self.media_command(media::Command::Seek(to));
    }

    /// A key over the full-screen scenes.
    fn shortcut(&mut self, key: VIRTUAL_KEY) {
        let (own, at, length) = {
            let s = self.media.state.lock().unwrap();
            let run = if s.playing { s.at.elapsed().as_secs_f32() } else { 0.0 };
            (s.own, s.position + run, s.track.as_ref().map_or(0.0, |t| t.duration))
        };
        match key {
            VK_LEFT => self.seek_to((at - 5.0).max(0.0)),
            VK_RIGHT if at + 5.0 < length => self.seek_to(at + 5.0),
            VK_UP | VK_DOWN if own => {
                self.player.set_volume(self.player.volume + if key == VK_UP { 0.05 } else { -0.05 });
                self.cfg.volume = self.player.volume;
                self.cfg.save();
            }
            VK_S if own => self.player.set_shuffle(!self.player.shuffle),
            VK_R if own => self.player.next_repeat(),
            VK_M if own => self.player.mute(),
            _ => {}
        }
    }

    fn end_direct(&mut self) {
        self.direct = None;
        self.player.end_direct();
    }

    fn ask(&mut self, a: Ask) {
        if self.player.asleep {
            // The page has to be open for that.
            self.asking = Some(a);
            self.player.rouse = true;
            return;
        }
        if matches!(a, Ask::SignOut) {
            session::forget();
        }
        self.end_direct();
        self.player.stopped();
        match a {
            Ask::SignIn => web::sign_in(),
            Ask::SignOut => web::sign_out(),
            Ask::CancelSignIn => web::load_page(),
        }
        self.arrange();
    }
    /// After the page or its size changed.
    fn arrange(&mut self) {
        let Some(w) = &mut self.window else { return };
        layout(w.main);
        w.library_drawn = None;
        self.update_player();
        if web::signing_in() {
            web::focus();
        }
    }

    fn create_window(&mut self) -> Result<()> {
        unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let mon = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let (work, scale) = (mi.rcWork, dx as f32 / 96.0);
            let w = ((1440.0 * scale) as i32).min(work.right - work.left);
            let h = ((860.0 * scale) as i32).min(work.bottom - work.top);
            let (x, y) = ((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2);
            let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
            let main = create_window(w!("nightrust-window"), w!("NightRust"), WINDOW_EX_STYLE(0), WINDOW_STYLE_NORMAL, None, r)?;
            MAIN_HWND.set(main);
            let dark = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(main, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
            let mut show = SW_SHOWNORMAL;
            if let Some(p) = Place::load() {
                let wp = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    rcNormalPosition: RECT { left: p.left, top: p.top, right: p.right, bottom: p.bottom },
                    showCmd: SW_HIDE.0 as u32,
                    ..Default::default()
                };
                let _ = SetWindowPlacement(main, &wp);
                if p.maximized {
                    show = SW_SHOWMAXIMIZED;
                }
            }
            let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
            let made = create_window(w!("nightrust"), w!("settings"), WINDOW_EX_STYLE(0), style, Some(main), RECT { left: 0, top: 0, right: 1, bottom: 1 });
            let made = made.and_then(|panel| {
                let r = RECT { left: 0, top: 0, right: 1, bottom: 1 };
                Ok((panel, create_window(w!("nightrust"), w!("library"), WINDOW_EX_STYLE(0), style, Some(main), r)?))
            });
            let (panel, library) = match made {
                Ok(h) => h,
                Err(e) => {
                    MAIN_HWND.set(HWND::default());
                    let _ = DestroyWindow(main);
                    return Err(e);
                }
            };
            PANEL_HWND.set(panel);
            LIBRARY_HWND.set(library);
            let mut ui = Panel::default();
            ui.no_blood = self.no_blood;
            self.window = Some(Window { main, panel, shown: true, drawing: true, border: DWMWA_COLOR_DEFAULT, surface: None, scale, ui, library, library_surface: None, library_ui: Library::default(), library_drawn: None, library_dirty: false });
            if std::mem::take(&mut self.launch) {
                self.reveal = Some((Reveal::new(), None));
                REVEALING.set(true);
            }
            let _ = ShowWindow(main, show);
            layout(main);
            // Black at once, whatever the page takes to start.
            self.draw_reveal(false);
            self.resize_panel()?;
            self.resize_library()?;
            let _ = SetForegroundWindow(main);
        }
        Ok(())
    }

    /// Draws the logo reveal over the window, if it is playing. Without a window to see it in, or a
    /// surface to draw on, it is simply over.
    fn draw_reveal(&mut self, paced: bool) {
        let Some((reveal, surface)) = &mut self.reveal else { return };
        let Some(w) = self.window.as_ref().filter(|w| w.shown) else { return self.end_reveal() };
        let Some(t) = reveal.step() else { return self.end_reveal() };
        let (main, k) = (w.main, w.scale);
        let mut c = RECT::default();
        let _ = unsafe { GetClientRect(main, &mut c) };
        let size = (c.right.max(1) as u32, c.bottom.max(1) as u32);
        let fits = |s: &Surface| unsafe { s.target.GetPixelSize() }.width == size.0 && unsafe { s.target.GetPixelSize() }.height == size.1;
        if !surface.as_ref().is_some_and(fits) {
            *surface = None;
            self.p.flush();
            *surface = self.p.surface(main, size.0, size.1, true).ok();
        }
        let Some(s) = surface else { return self.end_reveal() };
        let (chain, target) = (s.chain.clone(), s.target.clone());
        shield(main, true);
        self.p.set_font(&self.cfg.font);
        self.p.begin(&target);
        scene::reveal(&mut self.p, size.0 as f32, size.1 as f32, k, t);
        let drawn = self.p.end().and_then(|_| unsafe { chain.Present(paced as u32, DXGI_PRESENT(0)).ok() });
        if drawn.is_err() {
            self.end_reveal();
        }
    }
    fn end_reveal(&mut self) {
        if self.reveal.take().is_none() {
            return;
        }
        REVEALING.set(false);
        self.p.flush();
        if let Some(w) = &self.window {
            shield(w.main, false);
            unsafe {
                if GetFocus() == w.main {
                    let _ = PostMessageW(Some(w.main), WM_SETFOCUS, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    fn hide_window(&mut self) {
        self.end_reveal();
        if let Some(w) = &self.window {
            set_full_screen(w.main, false);
            Place::save(w.main);
            unsafe {
                let _ = ShowWindow(w.main, SW_HIDE);
            }
        }
        self.cfg.save();
        self.window_shown(false);
    }

    /// The player stops drawing while nobody can see it.
    fn window_shown(&mut self, on: bool) {
        if let Some(w) = &mut self.window {
            // Size messages also arrive while the window is hidden.
            let on = on && unsafe { IsWindowVisible(w.main).as_bool() && !IsIconic(w.main).as_bool() };
            if on != w.shown {
                w.shown = on;
                self.update_player();
            }
        }
    }

    /// Whether the night screen or full-screen player completely hides the window.
    fn covered(&self) -> bool {
        let same_display = |w: &Window| unsafe {
            MonitorFromWindow(w.main, MONITOR_DEFAULTTONEAREST) == MonitorFromWindow(self.overlay, MONITOR_DEFAULTTONEAREST)
        };
        self.mode != Mode::Desktop && self.curtain >= 1.0 && self.window.as_ref().is_some_and(same_display)
    }

    /// The music player draws only while it can be seen. Behind a full-screen scene a bright video would
    /// otherwise flicker through the black.
    fn update_player(&mut self) {
        let covered = self.covered();
        if let Some(w) = &mut self.window {
            // Behind our own interface the page only makes the sound, so it is never drawn.
            let on = w.shown && !covered && (!web::built_in() || web::signing_in());
            if on != w.drawing {
                w.drawing = on;
                web::set_visible(on);
            }
        }
    }

    fn color_border(&mut self) {
        let Some(w) = &mut self.window else { return };
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let a = self.palette.accent;
        let color = c(a.0) | c(a.1) << 8 | c(a.2) << 16;
        if color != w.border {
            w.border = color;
            // Windows 10 has no coloured borders; it just refuses.
            let _ = unsafe { DwmSetWindowAttribute(w.main, DWMWA_BORDER_COLOR, (&raw const color).cast(), 4) };
        }
    }

    fn close_window(&mut self) {
        self.end_reveal();
        if let Some(w) = self.window.take() {
            Place::save(w.main);
            web::close();
            self.asking = None;
            drop(w.surface);
            drop(w.library_surface);
            unsafe {
                let _ = DestroyWindow(w.main);
            }
            self.cfg.save();
        }
    }

    fn web(&mut self, n: web::Notice) {
        if matches!(n, web::Notice::Ready | web::Notice::Stopped | web::Notice::Failed(_)) {
            self.media.still.store(false, Ordering::Relaxed);
        }
        if matches!(n, web::Notice::Ready) {
            if web::chosen() != self.cfg.service || web::built_in() != self.cfg.built_in() {
                // The service was changed while this one was starting.
                return self.reopen_web();
            }
            self.update_player();
        }
        let Some(w) = &mut self.window else { return };
        w.library_drawn = None;
        match n {
            web::Notice::Message(text) => {
                let was = self.player.ready;
                self.player.receive(&text);
                if !was && self.player.ready {
                    // Asked for while the page was closed, unless it turns out to be done already.
                    if let Some(a) = self.asking.take().filter(|a| matches!(a, Ask::SignOut) == self.player.signed_in) {
                        return self.ask(a);
                    }
                    if self.cfg.direct() && self.player.signed_in {
                        web::session(|n| push(Event::Web(n)));
                    } else if self.cfg.direct() {
                        self.end_direct();
                        session::forget();
                    }
                }
            }
            web::Notice::Session(cookie) => {
                if self.cfg.direct() && self.player.ready && self.player.signed_in && self.direct.as_ref().is_none_or(|d| d.cookie != cookie) {
                    self.end_direct();
                    session::save(&cookie, &self.player.zone);
                    self.direct = Some(direct::Direct::new(cookie, self.player.zone.clone()));
                }
            }
            web::Notice::Still(still) => self.media.still.store(still, Ordering::Relaxed),
            web::Notice::SignedIn => {
                if web::signing_in() {
                    web::load_page();
                    self.player.open(music::Kind::Home);
                    self.arrange();
                }
            }
            web::Notice::Crashed => {
                self.player.stopped();
                web::load_page();
                self.arrange();
            }
            web::Notice::Ready => {
                layout(w.main);
                web::set_visible(w.drawing);
                if w.shown && unsafe { GetForegroundWindow() } == w.main {
                    unsafe { SendMessageW(w.main, WM_SETFOCUS, None, None) };
                }
            }
            // The switch shows what is really the case.
            web::Notice::NoBlocker => self.cfg.block_ads = false,
            web::Notice::FullScreen(on) => set_full_screen(w.main, on),
            // Closed on purpose.
            web::Notice::Stopped if self.player.asleep => {}
            web::Notice::Stopped => {
                web::close();
                self.player.stopped();
                set_full_screen(w.main, false);
                // Once is bad luck; twice in a row is left until the window is opened again.
                let again = self.web_stopped.is_none_or(|t| t.elapsed() > Duration::from_secs(30));
                self.web_stopped = Some(Instant::now());
                if again {
                    self.start_page();
                }
            }
            web::Notice::Failed(e) => {
                let text = wide(&format!(
                    "The music player could not start. It needs the Microsoft Edge WebView2 Runtime, a free download from Microsoft.\n\n\
                     Lyrics still work for music playing in other apps.\n\n{e}"
                ));
                unsafe { MessageBoxW(Some(w.main), PCWSTR(text.as_ptr()), w!("NightRust"), MB_ICONWARNING) };
            }
        }
    }

    fn over(&self, child: impl Fn(&Window) -> HWND) -> bool {
        let Some(w) = self.window.as_ref().filter(|w| w.shown) else { return false };
        let mut at = POINT::default();
        unsafe { GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == child(w) }
    }

    fn resize_panel(&mut self) -> Result<()> {
        let Some(w) = &mut self.window else { return Ok(()) };
        let mut c = RECT::default();
        unsafe { GetClientRect(w.panel, &mut c)? };
        // One swap chain per window: the old one must go before a new one can be made.
        w.surface = None;
        self.p.flush();
        w.surface = Some(self.p.surface(w.panel, c.right as u32, c.bottom as u32, false)?);
        w.scale = unsafe { GetDpiForWindow(w.main) } as f32 / 96.0;
        // Fill it now, not when the next redraw is due.
        self.panel_drawn = None;
        Ok(())
    }

    fn resize_library(&mut self) -> Result<()> {
        let Some(w) = &mut self.window else { return Ok(()) };
        w.library_surface = None;
        self.p.flush();
        // Next to Spotify's own page, an unused picture of the window would cost memory.
        if web::built_in() {
            let mut c = RECT::default();
            unsafe { GetClientRect(w.library, &mut c)? };
            w.library_surface = Some(self.p.surface(w.library, c.right.max(1) as u32, c.bottom.max(1) as u32, false)?);
        }
        w.scale = unsafe { GetDpiForWindow(w.main) } as f32 / 96.0;
        w.library_drawn = None;
        Ok(())
    }

    /// Hides the cursor over the night screen, and over the player while the mouse rests.
    fn hide_cursor(&mut self) {
        let mouse = self.mouse();
        if mouse != self.mouse_at {
            (self.mouse_at, self.mouse_moved) = (mouse, Instant::now());
        }
        let hide = no_cursor(self.mode, self.mouse_moved.elapsed());
        if hide == NO_CURSOR.replace(hide) {
            return;
        }
        // Windows only asks when the mouse moves. On another display the cursor is left alone.
        let mut at = POINT::default();
        unsafe {
            if GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == self.overlay {
                SetCursor(if hide { None } else { LoadCursorW(None, IDC_ARROW).ok() });
            }
        }
    }

    fn mouse(&self) -> (f32, f32) {
        let mut at = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut at);
        }
        ((at.x - self.origin.0) as f32, (at.y - self.origin.1) as f32)
    }

    fn handle(&mut self, e: Event) -> Result<()> {
        match e {
            Event::Command(id) => self.command(id),
            Event::TrayMenu => self.tray_menu(),
            Event::Escape => self.set_mode(Mode::Desktop),
            Event::Space => self.media_command(media::Command::Toggle),
            Event::MediaKey(keys::SEEK, to) => {
                self.player.seek((to.max(0) as f32 / 1000.0).min(self.player.length()));
            }
            Event::MediaKey(code, _) => {
                if let Some(c) = keys::command(code, self.player.playing) {
                    self.player.command(c);
                }
            }
            Event::Click(x, y) => match self.mode {
                Mode::Desktop => {}
                Mode::Night => self.set_mode(Mode::Desktop),
                Mode::Player => {
                    let (own, seeks, length) = {
                        let s = self.media.state.lock().unwrap();
                        (s.own, s.seeks, s.track.as_ref().map_or(0.0, |t| t.duration))
                    };
                    if seeks && let Some(u) = scene::on_progress(self.size.0, self.size.1, x, y) {
                        self.scrub = Some(u * length);
                        return Ok(());
                    }
                    let hit = scene::buttons(self.size.0, self.size.1, own)
                        .into_iter()
                        .find(|b| (b.1 - x).hypot(b.2 - y) < b.3);
                    match hit.map(|b| b.0) {
                        Some(Button::Media(c)) => self.media_command(c),
                        Some(Button::Shuffle) => self.player.set_shuffle(!self.player.shuffle),
                        Some(Button::Repeat) => self.player.next_repeat(),
                        Some(Button::Night) => self.set_mode(Mode::Night),
                        Some(Button::Close) => self.set_mode(Mode::Desktop),
                        None => {}
                    }
                }
            },
            Event::Drop => {
                if let Some(to) = self.scrub.take() {
                    self.seek_to(to);
                }
            }
            Event::Shortcut(key) => self.shortcut(VIRTUAL_KEY(key)),
            Event::Mouse(kind, x, y) => {
                if let Some(w) = &mut self.window {
                    let k = w.scale;
                    let i = w.input(kind);
                    (i.x, i.y) = (x / k, y / k);
                }
            }
            Event::Wheel(kind, by) => {
                if let Some(w) = &mut self.window {
                    w.input(kind).wheel += by;
                }
            }
            Event::Press(kind, down) => {
                if let Some(w) = &mut self.window {
                    let i = w.input(kind);
                    i.press |= down;
                    i.down = down;
                    if !down {
                        self.cfg.volume = self.player.volume;
                        self.cfg.save();
                    }
                }
            }
            Event::Menu => {
                if let Some(w) = &mut self.window {
                    w.input(Kind::Library).menu = true;
                }
            }
            Event::Char(c) => {
                if let Some(w) = &mut self.window {
                    w.library_drawn = None;
                    w.library_ui.char(c, &mut self.player);
                }
            }
            Event::Key(key) => {
                if let Some(w) = &mut self.window {
                    w.library_drawn = None;
                    w.library_ui.key(key, &mut self.player);
                }
            }
            Event::WindowClose => self.hide_window(),
            Event::WindowShown(on) => self.window_shown(on),
            Event::Web(n) => self.web(n),
            Event::Resized(Kind::Library) => self.resize_library()?,
            Event::Resized(_) => self.resize_panel()?,
            Event::DisplaysChanged => self.place()?,
        }
        Ok(())
    }

    /// Keeps the hidden page, the media watcher and Windows in step with our own player.
    fn run_player(&mut self) {
        self.player.tick();
        let modes = (self.player.shuffle, self.player.repeat, self.player.minutes);
        // Not at every step of a slider that is being dragged.
        let held = self.window.as_ref().is_some_and(|w| w.library_ui.input.down);
        if !held && modes != (self.cfg.shuffle, self.cfg.repeat, self.cfg.sleep_minutes) {
            (self.cfg.shuffle, self.cfg.repeat, self.cfg.sleep_minutes) = modes;
            self.cfg.save();
            if let Some(w) = &mut self.window {
                w.library_drawn = None;
            }
        }
        if let Some(d) = &self.direct {
            for r in self.player.take_direct(direct::answers) {
                d.ask(r);
            }
            for a in d.done() {
                self.player.answered(a);
                if let Some(w) = &mut self.window {
                    w.library_drawn = None;
                }
            }
        }
        if self.player.wakes() {
            self.open_web();
        } else if self.cfg.built_in() && self.cfg.service == Service::Spotify && !self.player.asleep && !web::signing_in()
            && self.player.idle_for(self.rest)
        {
            // Spotify's page takes most of the memory, also while it is silent.
            self.player.sleep();
            web::close();
        }
        // A sign-in on show must not be loaded away.
        if self.cfg.built_in() && !self.player.asleep && !web::signing_in() {
            let before = self.player.refresh;
            self.player.retry();
            if let Some(w) = self.window.as_mut().filter(|_| self.player.refresh != before) {
                w.library_drawn = None;
            }
        }
        if std::mem::take(&mut self.player.refresh) {
            web::load_page();
        }
        for m in self.player.take_messages() {
            web::send(&m);
        }
        let ours = self.cfg.built_in();
        self.media.site.store(!ours, Ordering::Relaxed);
        let own = self.player.track().filter(|_| ours).map(|track| media::Own {
            track,
            playing: self.player.playing,
            position: self.player.position(),
            at: Instant::now(),
            art: self.player.song().map_or(String::new(), |s| s.art.clone()),
        });
        *self.media.own.lock().unwrap() = own;
        if let Some(k) = &mut self.keys {
            let song = self.player.song().filter(|_| ours).map(|s| (&*s.title, &*s.artist, &*s.art));
            let _ = k.tell(song, self.player.playing);
            let _ = k.tell_place(self.player.position(), self.player.length(), self.player.playing);
        }
    }

    /// Says below the choice why Blood can't be used.
    fn no_blood(&mut self, why: &'static str) {
        self.no_blood = Some(why);
        if let Some(w) = &mut self.window {
            w.ui.no_blood = Some(why);
        }
    }

    fn run_updates(&mut self) {
        if self.cfg.check_updates && self.update_checked.is_none_or(|t| t.elapsed() > DAY) {
            self.update_checked = Some(Instant::now());
            update::check(&self.update);
        }
        // The setup is waiting to replace this program.
        if *self.update.lock().unwrap() == update::State::Installing {
            self.quit = true;
        }
    }

    fn draw_library(&mut self) -> Result<()> {
        let hovered = self.over(|w| w.library);
        let new = self.thumbs.arrive(&self.p);
        let Some(w) = &mut self.window else { return Ok(()) };
        let Some(surface) = &w.library_surface else { return Ok(()) };
        // One more frame once the pointer has left, so no highlight stays behind.
        let left = !hovered && w.library_ui.input.x >= 0.0;
        let every = if w.library_dirty || left || w.library_ui.motion.busy { MOUSE_FRAME } else { LIBRARY_FRAME };
        if !new && w.library_drawn.is_some_and(|t| t.elapsed() < every) {
            return Ok(());
        }
        w.library_dirty = false;
        w.library_drawn = Some(Instant::now());
        let ui = &mut w.library_ui;
        if !hovered && !ui.input.down && !ui.input.press {
            ui.input.x = -1.0;
        }
        ui.motion.on = self.cfg.animations;
        ui.design = self.cfg.design;
        ui.sung = {
            let s = self.media.state.lock().unwrap();
            match (&s.song, &s.track, self.player.track()) {
                (Some(song), Some(t), Some(own)) if t.title == own.title && t.artist == own.artist => library::sung(&song.lines),
                _ => Vec::new(),
            }
        };
        let (chain, target) = (surface.chain.clone(), surface.target.clone());
        let size = unsafe { target.GetSize() };
        self.p.begin(&target);
        let ask = ui.draw(
            &mut self.p, w.scale, size.width / w.scale, size.height / w.scale, self.palette, &mut self.player, &mut self.thumbs,
            web::signing_in(),
        );
        if std::mem::take(&mut ui.input.press) {
            // Show at once what the click did.
            w.library_drawn = None;
        }
        self.p.end()?;
        unsafe { chain.Present(0, DXGI_PRESENT(0)).ok()? };
        if let Some(a) = ask {
            self.ask(a);
        }
        Ok(())
    }

    /// Draws whatever is showing. Returns false when there was nothing to draw.
    fn frame(&mut self) -> Result<bool> {
        self.media.others.store(self.cfg.follow_others, Ordering::Relaxed);
        self.run_player();
        self.run_updates();
        let s = self.media.state.lock().unwrap().clone();
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        let song_t = self.clock.tick(&s) + self.cfg.offset;

        let want = if self.cfg.match_album { s.palette } else { None }.unwrap_or_else(|| self.cfg.palette());
        self.palette = self.palette.mix(want, (dt * 4.0).min(1.0));
        self.color_border();
        self.p.set_font(&self.cfg.font);

        if self.cfg.auto_player && self.mode == Mode::Desktop && s.playing {
            let mut li = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            unsafe {
                let _ = GetLastInputInfo(&mut li);
                let now = GetTickCount();
                let idle = now.wrapping_sub(li.dwTime).min(now.wrapping_sub(self.snooze));
                if idle > self.cfg.idle_minutes.max(1) * 60_000 && !full_screen_in_front() {
                    self.set_mode(Mode::Player);
                }
            }
        }

        // With nothing playing the desktop stays clear, apart from a moment of glow while it is adjusted.
        let preview = self.tweaked.is_some_and(|t| t.elapsed() < GLOW_PREVIEW);
        // Previews move while music plays or the mouse is over the settings.
        let hovered = self.over(|w| w.panel);
        if hovered && !s.playing {
            self.demo_t = (self.demo_t + dt) % DEMO_LEN;
        }
        let demo_t = self.demo_t;
        let live = s.playing || self.mode != Mode::Desktop;
        let song = match &s.song {
            Some(song) if live && s.track.is_some() => Some((song.clone(), song_t)),
            _ => None,
        };
        let full = self.mode != Mode::Desktop;
        let lyrics_on = full || self.cfg.show_lyrics;
        let glow_on = self.cfg.show_glow && (s.playing || preview || full);
        let on = full || self.curtain > 0.0 || glow_on || (lyrics_on && song.is_some());
        self.show(on);
        self.hide_cursor();

        let awake = self.cfg.keep_awake && s.playing && on;
        if awake != self.awake {
            self.awake = awake;
            let flags = if awake { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
            unsafe { SetThreadExecutionState(flags) };
        }

        if on {
            let step = dt / 0.45;
            self.curtain = if full { (self.curtain + step).min(1.0) } else { (self.curtain - step).max(0.0) };
            self.back(full && self.curtain >= 1.0);
            self.update_player();
            let curtain = styles::smooth(self.curtain);
            let (w, h) = self.size;
            let (loud, beat) = if self.cfg.pulse && self.cfg.show_glow && s.playing {
                self.ear.read().unwrap_or_else(|| (Some((self.meter.read(dt) * 1.3).min(1.0)), 0.0))
            } else {
                self.ear.rest();
                (None, 0.0)
            };
            let (glow_t, level) = self.pulse.step(dt, loud, beat);

            if self.mode == Mode::Player {
                let id = s.cover.as_ref().map(|c| Arc::as_ptr(c) as usize);
                if self.cover.as_ref().map(|c| c.0) != id {
                    self.cover = None;
                    if let (Some(id), Some(c)) = (id, &s.cover) {
                        let sharp = self.p.image(c.w, c.h, &c.bgra)?;
                        let soft = self.p.blurred(&sharp, c.w.min(c.h) as f32 * 0.035)?;
                        self.cover = Some((id, CoverArt { sharp, soft }));
                    }
                }
            }
            if self.mode == Mode::Desktop && self.curtain <= 0.0 {
                self.cover = None;
            }
            let veil = if self.mode == Mode::Player && song.is_some() { 1.0 } else { 0.0 };
            self.veil += (veil - self.veil).clamp(-dt / 0.6, dt / 0.6);
            let mouse = self.mouse();
            let length = s.track.as_ref().map_or(0.0, |t| t.duration);
            if self.scrub.is_some() {
                let (left, _, wide) = scene::progress(w, h);
                self.scrub = Some(((mouse.0 - left) / wide).clamp(0.0, 1.0) * length);
            }
            let now = scene::Controls {
                playing: s.playing,
                modes: s.own.then_some((self.player.shuffle, self.player.repeat)),
                at: self.scrub.unwrap_or(self.clock.t),
                length,
                seeks: s.seeks,
                held: self.scrub.is_some(),
            };
            let Some(surface) = &self.surface else { return Err(E_POINTER.into()) };
            let (chain, target) = (surface.chain.clone(), surface.target.clone());
            self.p.begin(&target);
            match self.mode {
                Mode::Player => {
                    let (title, artist) = s.track.as_ref().map_or(("", ""), |t| (&t.title, &t.artist));
                    let art = self.cover.as_ref().map(|c| &c.1);
                    scene::player(&mut self.p, w, h, art, title, artist, &now, mouse, styles::smooth(self.veil), &look::Look::of(self.cfg.design, self.palette), curtain);
                }
                Mode::Night => {
                    let hint = 0.8 * (1.0 - styles::smooth(self.mode_since.elapsed().as_secs_f32() - 4.0));
                    scene::night(&mut self.p, w, h, curtain, hint);
                }
                Mode::Desktop if curtain > 0.0 => {
                    self.p.fill(painter::rect(0.0, 0.0, w, h), 0.0, config::Rgb::BLACK, curtain)
                }
                Mode::Desktop => {}
            }
            if glow_on {
                scene::glow(&mut self.p, w, h, glow_t, level, self.cfg.thickness, self.cfg.glow, self.cfg.edge, self.palette, 1.0);
            }
            if let Some((song, t)) = &song
                && lyrics_on
            {
                let night = self.mode == Mode::Night;
                let size = h * if night { 0.085 } else { 0.058 } * self.cfg.size;
                let view = View {
                    cx: w / 2.0,
                    cy: h * if night { scene::NIGHT_LYRICS } else { self.cfg.position },
                    w,
                    h: if night { h * 0.8 } else { size * 7.0 },
                    size,
                    alpha: if night { curtain } else { 1.0 - curtain },
                    icons: self.cfg.icons,
                    shadow: !night,
                };
                if self.mode == Mode::Player {
                    let view = scene::player_view(w, h, self.cfg.size, self.cfg.icons, curtain);
                    self.p.clip(painter::rect(0.0, 0.0, w, h * scene::PLAYER_LYRICS_END));
                    styles::draw(self.cfg.style, &mut self.p, song, *t, view, self.palette);
                    self.p.unclip();
                } else {
                    styles::draw(self.cfg.style, &mut self.p, song, *t, view, self.palette);
                }
            }
            self.p.end()?;
            unsafe { chain.Present(self.interval, DXGI_PRESENT(0)).ok()? };
        }

        let mut actions = Vec::new();
        // Dragging a slider stays at full rate.
        let (moving, left) =
            self.window.as_ref().map_or((false, false), |w| (w.ui.motion.busy, !hovered && w.ui.input.x >= 0.0));
        let every = if moving { MOUSE_FRAME } else if hovered || left { PANEL_FRAME } else if s.playing { PANEL_ASIDE } else { PANEL_IDLE };
        let due = self.panel_drawn.is_none_or(|t| t.elapsed() >= every);
        let panel_shown = self.window.as_ref().is_some_and(|w| w.shown) && BEFORE_FULL.get().is_none() && !self.covered();
        let revealing = self.reveal.is_some();
        if !on && !revealing && !(panel_shown && due) {
            // Nothing else paces the loop here. Messages end the wait, so the music player is never held up.
            let left = |drawn: Option<Instant>, every: Duration| drawn.map_or(Duration::ZERO, |t| every.saturating_sub(t.elapsed()));
            let library = self.window.as_ref().filter(|w| w.library_dirty || w.library_ui.motion.busy).map(|w| left(w.library_drawn, MOUSE_FRAME));
            let next = left(self.panel_drawn, every).min(library.unwrap_or(PANEL_IDLE)).as_millis() as u32 + 1;
            let wait = if panel_shown { next.min(60) } else { 50 };
            unsafe { MsgWaitForMultipleObjects(None, false, wait, QS_ALLINPUT) };
        }
        if panel_shown {
            self.draw_library()?;
        }
        if let Some(w) = &mut self.window
            && panel_shown
            && (due || w.ui.input.down || w.ui.input.press || w.ui.input.wheel != 0.0)
        {
            self.panel_drawn = Some(Instant::now());
            if !hovered && !w.ui.input.down && !w.ui.input.press {
                // No highlight left behind once the mouse is gone.
                w.ui.input.x = -1.0;
            }
            // A paused song stays frozen in the previews. Demo lines are for when it has no lyrics to show there.
            let fallback = match &s.song {
                Some(song) if s.track.is_some() && song.singing(song_t) => (song.clone(), song_t),
                _ => (Arc::new(self.demo.clone()), demo_t),
            };
            let (song, t) = song.as_ref().unwrap_or(&fallback);
            let info = Info {
                title: s.track.as_ref().map_or("", |t| &t.title),
                artist: s.track.as_ref().map_or("", |t| &t.artist),
                status: s.status.clone(),
                song,
                t: *t,
                displays: monitors().len(),
                autostart: self.autostart,
                update: self.update.lock().unwrap().clone(),
            };
            let Some(surface) = &w.surface else { return Err(E_POINTER.into()) };
            let (chain, target) = (surface.chain.clone(), surface.target.clone());
            let height = unsafe { target.GetSize() }.height / w.scale;
            self.p.begin(&target);
            w.ui.motion.on = self.cfg.animations;
            actions = w.ui.draw(&mut self.p, w.scale, height, &mut self.cfg, self.palette, &info);
            w.ui.input.press = false;
            self.p.end()?;
            // The overlay's Present already waited for the display.
            let wait = if on || revealing { 0 } else { 1 };
            unsafe { chain.Present(wait, DXGI_PRESENT(0)).ok()? };
        }
        self.draw_reveal(!on);
        for a in actions {
            match a {
                Action::Night => self.set_mode(Mode::Night),
                Action::Player => self.set_mode(Mode::Player),
                Action::Service => {
                    // Saved at once, so the next start opens this one however NightRust is closed.
                    self.cfg.save();
                    self.reopen_web();
                }
                Action::CheckUpdate => update::check(&self.update),
                Action::InstallUpdate => update::install(&self.update),
                Action::Blood => {
                    self.cfg.blood = true;
                    self.cfg.save();
                    if swap::restart().is_ok() {
                        self.quit = true;
                    } else {
                        self.cfg.blood = false;
                        self.cfg.save();
                        self.no_blood("NightRust could not start again");
                    }
                }
                Action::SpotifyCheck => self.reopen_web(),
                Action::BlockAds if self.cfg.built_in() => self.reopen_web(),
                Action::BlockAds => web::block_ads(self.cfg.block_ads, |n| push(Event::Web(n))),
                Action::Autostart(on) => {
                    set_autostart(on);
                    self.autostart = autostart();
                }
                Action::NextDisplay => {
                    self.cfg.display = (self.cfg.display + 1) % monitors().len().max(1);
                    self.place()?;
                }
                Action::Changed => self.tweaked = Some(Instant::now()),
            }
        }
        Ok(on || panel_shown || self.reveal.is_some())
    }

    /// After a driver update or GPU reset every device object is dead; start over.
    fn recover(&mut self) -> Result<()> {
        self.end_reveal();
        self.cover = None;
        self.surface = None;
        if let Some(w) = &mut self.window {
            w.surface = None;
            w.library_surface = None;
        }
        self.thumbs.clear();
        self.p = Painter::new()?;
        self.place()?;
        self.resize_panel()?;
        self.resize_library()
    }

    fn run(&mut self) {
        let mut failures = 0;
        while !self.quit {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        return;
                    }
                    if ends_reveal(&m) {
                        self.end_reveal();
                        continue;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            let mut result = Ok(true);
            let events = EVENTS.take();
            let moves = !events.is_empty() && events.iter().all(|e| matches!(e, Event::Mouse(..)));
            for e in events {
                result = result.and(self.handle(e).map(|_| true));
            }
            // The overlay's Present paces the loop when it shows. Without it, only a click or key cuts this short.
            let since = self.last.elapsed();
            if moves && result.is_ok() && !self.visible && since < MOUSE_PASS {
                let left = (MOUSE_PASS - since).as_millis() as u32 + 1;
                unsafe { MsgWaitForMultipleObjects(None, false, left, QS_ALLINPUT & !QS_MOUSEMOVE) };
                continue;
            }
            match result.and_then(|_| self.frame()) {
                Ok(true) => failures = 0,
                Ok(false) => unsafe {
                    // Hidden: sleep until a message, or check the player four times a second.
                    MsgWaitForMultipleObjects(None, false, 250, QS_ALLINPUT);
                },
                Err(e) => {
                    eprintln!("graphics: {e}");
                    failures += 1;
                    if failures > 20 {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = self.recover();
                }
            }
        }
    }
}

fn main() {
    unsafe {
        // The music player only works on a single-threaded-apartment thread that handles messages.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--shot") {
        if let Err(e) = shot::run(&args[1..]) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.first().is_some_and(|a| a == "--now") {
        return media::report(args.get(1).and_then(|n| n.parse().ok()).unwrap_or(10));
    }
    let args = swap::wait(args);
    let mut cfg = Config::load();
    let wanted_blood = cfg.blood;
    if swap::handed_over(&mut cfg, &args) {
        return;
    }
    unsafe {
        // For trying the reveal out where Windows keeps movement off, beside a NightRust that is open.
        let trying = std::env::var_os("NIGHTRUST_REVEAL").is_some();
        let name = if trying { w!("Local\\nightrust-reveal") } else { w!("Local\\nightrust-single") };
        let _mutex = CreateMutexW(None, false, name);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(w!("nightrust"), w!("nightrust overlay")) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(h), WM_OPEN, WPARAM(0), LPARAM(0));
            }
            return;
        }
        update::tidy();
        limit::start(cfg.memory_limit);
        match App::new(cfg) {
            Ok(mut app) => {
                app.no_blood = swap::missing().or(wanted_blood.then_some("The Blood version could not start"));
                let hidden = args.iter().any(|a| a == "--background");
                app.launch = reveal::wanted(hidden, app.cfg.animations, motion::wanted_by_windows(), trying);
                if !hidden {
                    push(Event::Command(CMD_OPEN));
                }
                app.run();
                app.close_window();
                app.tray(NIM_DELETE);
            }
            Err(e) => {
                let text = wide(&format!("NightRust could not start.\n\n{e}"));
                MessageBoxW(None, PCWSTR(text.as_ptr()), w!("NightRust"), MB_ICONERROR);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_hides_only_in_full_screen() {
        let (moving, resting) = (Duration::from_millis(100), Duration::from_secs(60));
        assert!(no_cursor(Mode::Night, moving) && no_cursor(Mode::Night, resting));
        assert!(!no_cursor(Mode::Player, moving) && no_cursor(Mode::Player, resting));
        assert!(!no_cursor(Mode::Desktop, moving) && !no_cursor(Mode::Desktop, resting));
    }

    #[test]
    fn fast_displays_are_not_drawn_on_every_refresh() {
        for (hz, n) in [(0, 1), (30, 1), (59, 1), (60, 1), (75, 1), (100, 1), (119, 2), (120, 2), (144, 2), (165, 2), (240, 4), (360, 4)] {
            assert_eq!(refreshes(hz), n, "{hz} Hz");
        }
        assert!(monitors().into_iter().all(|m| refresh_rate(m) >= 24));
    }

    #[test]
    fn clock_holds_still_while_paused() {
        let wait = || std::thread::sleep(std::time::Duration::from_millis(30));
        let mut s = media::State {
            track: None, playing: true, position: 10.0, at: Instant::now(), song: None,
            status: lyrics::Status::Idle, cover: None, palette: None, own: false, seeks: false,
        };
        let mut c = Clock { t: 0.0, at: Instant::now() };
        let a = c.tick(&s);
        wait();
        let b = c.tick(&s);
        assert!(b > a);
        // The player's last report differs a little from where the clock got to.
        (s.playing, s.position) = (false, b + 0.3);
        for _ in 0..3 {
            wait();
            assert_eq!(c.tick(&s), b);
        }
        // Seeking while paused still moves.
        s.position = 60.0;
        assert_eq!(c.tick(&s), 60.0);
    }
}
