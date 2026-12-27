#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! nightrust: word-by-word lyrics, edge glow and a night screen for whatever Windows is playing.
mod artwork;
mod config;
mod icons;
mod lyrics;
mod media;
mod painter;
mod panel;
mod scene;
mod shot;
mod styles;
mod web;

use config::{Config, Palette, Style};
use lyrics::{DEMO_LEN, Song};
use painter::{Painter, Surface, wide};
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

const KEY_LYRICS: usize = 1;
const KEY_NIGHT: usize = 2;
const KEY_PLAYER: usize = 3;
const KEY_STYLE: usize = 4;
const CMD_OPEN: usize = 10;
const CMD_GLOW: usize = 11;
const CMD_QUIT: usize = 12;

/// The settings previews are drawn this often; every display refresh would cost several times more.
const PANEL_FRAME: Duration = Duration::from_millis(32);
/// With nothing playing and the mouse elsewhere the previews stand still, so a rare redraw is enough.
const PANEL_IDLE: Duration = Duration::from_millis(250);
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
    PanelMouse(f32, f32),
    PanelButton(bool),
    PanelWheel(f32),
    PanelResized,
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
}
thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static MAIN_HWND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static PANEL_HWND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// Where the window was before a video went full screen.
    static BEFORE_FULL: Cell<Option<WINDOWPLACEMENT>> = const { Cell::new(None) };
}
fn push(e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let kind = if PANEL_HWND.get() == hwnd {
        Kind::Panel
    } else if MAIN_HWND.get() == hwnd {
        Kind::Main
    } else {
        Kind::Overlay
    };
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
            WM_LBUTTONDOWN if kind == Kind::Panel => {
                SetCapture(hwnd);
                push(Event::PanelMouse(x, y));
                push(Event::PanelButton(true));
            }
            WM_LBUTTONUP if kind == Kind::Panel => {
                let _ = ReleaseCapture();
                push(Event::PanelButton(false));
            }
            WM_CAPTURECHANGED if kind == Kind::Panel => push(Event::PanelButton(false)),
            WM_MOUSEMOVE if kind == Kind::Panel => push(Event::PanelMouse(x, y)),
            WM_MOUSEWHEEL if kind == Kind::Panel => push(Event::PanelWheel((wp.0 >> 16) as i16 as f32 / 120.0 * 90.0)),
            WM_LBUTTONDOWN if kind == Kind::Overlay => push(Event::Click(x, y)),
            WM_SIZE if kind == Kind::Main => {
                let shown = wp.0 as u32 != SIZE_MINIMIZED;
                if shown {
                    layout(hwnd);
                }
                push(Event::WindowShown(shown));
            }
            WM_SIZE if kind == Kind::Panel => push(Event::PanelResized),
            WM_MOVE if kind == Kind::Main => web::moved(),
            WM_SETFOCUS if kind == Kind::Main => web::focus(),
            WM_GETMINMAXINFO if kind == Kind::Main => {
                let k = GetDpiForWindow(hwnd) as f32 / 96.0;
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT { x: (MIN_SIZE.0 * k) as i32, y: (MIN_SIZE.1 * k) as i32 };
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
        web::fit(RECT { left: 0, top: 0, right: split, bottom: c.bottom });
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
}

struct App {
    cfg: Config,
    media: media::Media,
    p: Painter,
    overlay: HWND,
    /// None only while being replaced: a window can have just one swap chain at a time.
    surface: Option<Surface>,
    size: (f32, f32),
    origin: (i32, i32),
    visible: bool,
    mode: Mode,
    /// 0..1 fade of the full-screen scenes.
    curtain: f32,
    /// How far the player cover is dimmed behind lyrics.
    veil: f32,
    mode_since: Instant,
    /// Input tick count when the night screen last closed, so idling does not reopen it at once.
    snooze: u32,
    window: Option<Window>,
    /// When the music player last stopped by itself.
    web_stopped: Option<Instant>,
    tweaked: Option<Instant>,
    demo_t: f32,
    icon: HICON,
    clock: Clock,
    meter: Meter,
    palette: Palette,
    cover: Option<(usize, CoverArt)>,
    demo: Song,
    start: Instant,
    last: Instant,
    panel_drawn: Option<Instant>,
    awake: bool,
    autostart: bool,
    quit: bool,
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
            let all = monitors();
            let r = all.get(cfg.display).or(all.first()).copied().unwrap_or(RECT { left: 0, top: 0, right: 1280, bottom: 720 });
            let overlay =
                create_window(w!("nightrust"), w!("nightrust overlay"), OVERLAY_BASE | OVERLAY_THROUGH, WS_POPUP, None, r)?;
            SetLayeredWindowAttributes(overlay, COLORREF(0), 255, LWA_ALPHA)?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let p = Painter::new()?;
            let surface = Some(p.surface(overlay, w as u32, h as u32, true)?);

            let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            for (id, key) in [(KEY_LYRICS, 'L'), (KEY_NIGHT, 'N'), (KEY_PLAYER, 'P'), (KEY_STYLE, 'S')] {
                // Another program may own the combination; the tray menu still works.
                let _ = RegisterHotKey(Some(overlay), id as i32, mods, key as u32);
            }
            let media = media::start(cfg.follow_others);
            let mut app = App {
                palette: cfg.palette(),
                cfg,
                media,
                p,
                overlay,
                surface,
                size: (w as f32, h as f32),
                origin: (r.left, r.top),
                visible: false,
                mode: Mode::Desktop,
                curtain: 0.0,
                veil: 0.0,
                mode_since: Instant::now(),
                snooze: 0,
                window: None,
                web_stopped: None,
                tweaked: None,
                // Mid-line, so the previews are never blank at first.
                demo_t: 6.0,
                icon,
                clock: Clock { t: 0.0, at: Instant::now() },
                meter: Meter { meter: Meter::open(), opened: Instant::now(), level: 0.0 },
                cover: None,
                demo: Song::demo(),
                start: Instant::now(),
                last: Instant::now(),
                panel_drawn: None,
                awake: false,
                autostart: autostart(),
                quit: false,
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
        for (to, from) in d.szTip.iter_mut().zip("nightrust".encode_utf16()) {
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
            let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, w!("Open nightrust"));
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
        self.mode = mode;
        self.mode_since = Instant::now();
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
        if let Some(w) = &self.window {
            web::open(w.main, self.cfg.service, self.cfg.block_ads, |n| push(Event::Web(n)));
        }
        self.window_shown(true);
        Ok(())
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
            let main = create_window(w!("nightrust-window"), w!("nightrust"), WINDOW_EX_STYLE(0), WINDOW_STYLE_NORMAL, None, r)?;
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
            let panel = match made {
                Ok(h) => h,
                Err(e) => {
                    MAIN_HWND.set(HWND::default());
                    let _ = DestroyWindow(main);
                    return Err(e);
                }
            };
            PANEL_HWND.set(panel);
            self.window = Some(Window { main, panel, shown: true, drawing: true, border: DWMWA_COLOR_DEFAULT, surface: None, scale, ui: Panel::default() });
            let _ = ShowWindow(main, show);
            layout(main);
            self.resize_panel()?;
            let _ = SetForegroundWindow(main);
        }
        Ok(())
    }

    fn hide_window(&mut self) {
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
            let on = w.shown && !covered;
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
        if let Some(w) = self.window.take() {
            Place::save(w.main);
            web::close();
            drop(w.surface);
            unsafe {
                let _ = DestroyWindow(w.main);
            }
            self.cfg.save();
        }
    }

    fn web(&mut self, n: web::Notice) {
        let Some(w) = &self.window else { return };
        match n {
            web::Notice::Ready => {
                layout(w.main);
                web::set_visible(w.drawing);
                if w.shown && unsafe { GetForegroundWindow() } == w.main {
                    web::focus();
                }
            }
            // The switch shows what is really the case.
            web::Notice::NoBlocker => self.cfg.block_ads = false,
            web::Notice::FullScreen(on) => set_full_screen(w.main, on),
            web::Notice::Stopped => {
                web::close();
                set_full_screen(w.main, false);
                // Once is bad luck; twice in a row is left until the window is opened again.
                let again = self.web_stopped.is_none_or(|t| t.elapsed() > Duration::from_secs(30));
                self.web_stopped = Some(Instant::now());
                if again {
                    web::open(w.main, self.cfg.service, self.cfg.block_ads, |n| push(Event::Web(n)));
                }
            }
            web::Notice::Failed(e) => {
                let text = wide(&format!(
                    "The music player could not start. It needs the Microsoft Edge WebView2 Runtime, a free download from Microsoft.\n\n\
                     Lyrics still work for music playing in other apps.\n\n{e}"
                ));
                unsafe { MessageBoxW(Some(w.main), PCWSTR(text.as_ptr()), w!("nightrust"), MB_ICONWARNING) };
            }
        }
    }

    fn over_panel(&self) -> bool {
        let Some(w) = self.window.as_ref().filter(|w| w.shown) else { return false };
        let mut at = POINT::default();
        unsafe { GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == w.panel }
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
            Event::Space => {
                let _ = self.media.commands.send(media::Command::Toggle);
            }
            Event::Click(x, y) => match self.mode {
                Mode::Desktop => {}
                Mode::Night => self.set_mode(Mode::Desktop),
                Mode::Player => {
                    let hit = scene::buttons(self.size.0, self.size.1)
                        .into_iter()
                        .find(|b| (b.1 - x).hypot(b.2 - y) < b.3);
                    match hit.map(|b| b.0) {
                        Some(Button::Media(c)) => {
                            let _ = self.media.commands.send(c);
                        }
                        Some(Button::Night) => self.set_mode(Mode::Night),
                        Some(Button::Close) => self.set_mode(Mode::Desktop),
                        None => {}
                    }
                }
            },
            Event::PanelMouse(x, y) => {
                if let Some(w) = &mut self.window {
                    (w.ui.input.x, w.ui.input.y) = (x / w.scale, y / w.scale);
                }
            }
            Event::PanelWheel(by) => {
                if let Some(w) = &mut self.window {
                    w.ui.input.wheel += by;
                }
            }
            Event::PanelButton(down) => {
                if let Some(w) = &mut self.window {
                    w.ui.input.press |= down;
                    w.ui.input.down = down;
                    if !down {
                        self.cfg.save();
                    }
                }
            }
            Event::WindowClose => self.hide_window(),
            Event::WindowShown(on) => self.window_shown(on),
            Event::Web(n) => self.web(n),
            Event::PanelResized => self.resize_panel()?,
            Event::DisplaysChanged => self.place()?,
        }
        Ok(())
    }

    /// Draws whatever is showing. Returns false when there was nothing to draw.
    fn frame(&mut self) -> Result<bool> {
        self.media.others.store(self.cfg.follow_others, Ordering::Relaxed);
        let s = self.media.state.lock().unwrap().clone();
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        let time = self.start.elapsed().as_secs_f32();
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
        let hovered = self.over_panel();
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

        let awake = self.cfg.keep_awake && s.playing && on;
        if awake != self.awake {
            self.awake = awake;
            let flags = if awake { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
            unsafe { SetThreadExecutionState(flags) };
        }

        if on {
            let goal = if full { 1.0 } else { 0.0 };
            let step = dt / 0.45;
            self.curtain = if goal > self.curtain { (self.curtain + step).min(1.0) } else { (self.curtain - step).max(0.0) };
            self.update_player();
            let curtain = styles::smooth(self.curtain);
            let (w, h) = self.size;
            let level = if self.cfg.pulse && s.playing { (self.meter.read(dt) * 1.3).min(1.0) } else { 0.5 };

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
            let veil = if self.mode == Mode::Player && song.is_some() { 1.0 } else { 0.0 };
            self.veil += (veil - self.veil).clamp(-dt / 0.6, dt / 0.6);
            let mouse = self.mouse();
            let Some(surface) = &self.surface else { return Err(E_POINTER.into()) };
            let (chain, target) = (surface.chain.clone(), surface.target.clone());
            self.p.begin(&target);
            match self.mode {
                Mode::Player => {
                    let (title, artist) = s.track.as_ref().map_or(("", ""), |t| (&t.title, &t.artist));
                    let art = self.cover.as_ref().map(|c| &c.1);
                    scene::player(&mut self.p, w, h, art, title, artist, s.playing, mouse, styles::smooth(self.veil), curtain);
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
                scene::glow(&mut self.p, w, h, time, level, self.cfg.thickness, self.cfg.glow, self.palette, 1.0);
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
            // The cursor hides on the still parts of the full-screen scenes.
            if self.mode == Mode::Night && self.mode_since.elapsed().as_secs_f32() > 0.5 {
                unsafe { SetCursor(None) };
            }
            unsafe { chain.Present(1, DXGI_PRESENT(0)).ok()? };
        }

        let mut actions = Vec::new();
        // Dragging a slider stays at full rate.
        let every = if s.playing || hovered { PANEL_FRAME } else { PANEL_IDLE };
        let due = self.panel_drawn.is_none_or(|t| t.elapsed() >= every);
        let panel_shown = self.window.as_ref().is_some_and(|w| w.shown) && BEFORE_FULL.get().is_none() && !self.covered();
        if !on && !(panel_shown && due) {
            // Nothing else paces the loop here. Messages end the wait, so the music player is never held up.
            let wait = if !panel_shown { 50 } else if every == PANEL_FRAME { 5 } else { 60 };
            unsafe { MsgWaitForMultipleObjects(None, false, wait, QS_ALLINPUT) };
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
            };
            let Some(surface) = &w.surface else { return Err(E_POINTER.into()) };
            let (chain, target) = (surface.chain.clone(), surface.target.clone());
            let height = unsafe { target.GetSize() }.height / w.scale;
            self.p.begin(&target);
            actions = w.ui.draw(&mut self.p, w.scale, height, &mut self.cfg, self.palette, &info);
            w.ui.input.press = false;
            self.p.end()?;
            // The overlay's Present already waited for the display.
            let wait = if on { 0 } else { 1 };
            unsafe { chain.Present(wait, DXGI_PRESENT(0)).ok()? };
        }
        for a in actions {
            match a {
                Action::Night => self.set_mode(Mode::Night),
                Action::Player => self.set_mode(Mode::Player),
                Action::Service => web::go(self.cfg.service),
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
        Ok(on || panel_shown)
    }

    /// After a driver update or GPU reset every device object is dead; start over.
    fn recover(&mut self) -> Result<()> {
        self.cover = None;
        self.surface = None;
        if let Some(w) = &mut self.window {
            w.surface = None;
        }
        self.p = Painter::new()?;
        self.place()?;
        self.resize_panel()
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
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            let mut result = Ok(true);
            for e in EVENTS.take() {
                result = result.and(self.handle(e).map(|_| true));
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
    unsafe {
        let _mutex = CreateMutexW(None, false, w!("Local\\nightrust-single"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(w!("nightrust"), w!("nightrust overlay")) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(h), WM_OPEN, WPARAM(0), LPARAM(0));
            }
            return;
        }
        match App::new(Config::load()) {
            Ok(mut app) => {
                if !args.iter().any(|a| a == "--background") {
                    push(Event::Command(CMD_OPEN));
                }
                app.run();
                app.close_window();
                app.tray(NIM_DELETE);
            }
            Err(e) => {
                let text = wide(&format!("nightrust could not start.\n\n{e}"));
                MessageBoxW(None, PCWSTR(text.as_ptr()), w!("nightrust"), MB_ICONERROR);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_holds_still_while_paused() {
        let wait = || std::thread::sleep(std::time::Duration::from_millis(30));
        let mut s = media::State {
            track: None, playing: true, position: 10.0, at: Instant::now(), song: None,
            status: lyrics::Status::Idle, cover: None, palette: None,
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
