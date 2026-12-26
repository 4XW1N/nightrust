//! YouTube Music in its own small window, on the WebView2 engine that ships with Windows.
//! nightrust reads what it plays through Windows' media controls, like any other player.
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

const HOME: &str = "https://music.youtube.com/";
/// nightrust recognises the player by the "youtube-music" in this id.
const APP_ID: PCWSTR = w!("nightrust.youtube-music");
const CLASS: PCWSTR = w!("nightrust-music");

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
struct Placement {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
}

struct View {
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    /// Where the window was before a video went full screen.
    static BEFORE_FULL: RefCell<Option<WINDOWPLACEMENT>> = const { RefCell::new(None) };
}

fn dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("nightrust")
}

fn load_placement() -> Option<Placement> {
    let p: Placement = serde_json::from_slice(&std::fs::read(dir("APPDATA").join("music.json")).ok()?).ok()?;
    let r = RECT { left: p.left, top: p.top, right: p.right, bottom: p.bottom };
    // Ignore a place on a display that is no longer connected.
    let seen = unsafe { !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() };
    (seen && r.right - r.left > 200 && r.bottom - r.top > 200).then_some(p)
}

fn save_placement(hwnd: HWND) {
    let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if let Some(before) = BEFORE_FULL.with_borrow(|b| *b) {
        wp = before;
    } else if unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_err() {
        return;
    }
    let r = wp.rcNormalPosition;
    let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || wp.flags.contains(WPF_RESTORETOMAXIMIZED);
    let p = Placement { left: r.left, top: r.top, right: r.right, bottom: r.bottom, maximized };
    let folder = dir("APPDATA");
    let _ = std::fs::create_dir_all(&folder);
    if let Ok(json) = serde_json::to_vec(&p) {
        let _ = std::fs::write(folder.join("music.json"), json);
    }
}

fn view<R>(f: impl FnOnce(&ICoreWebView2Controller, &ICoreWebView2) -> Result<R>) -> Option<R> {
    // Cloned out first: WebView2 calls can send messages straight back to this window.
    let (c, w) = VIEW.with_borrow(|v| v.as_ref().map(|v| (v.controller.clone(), v.web.clone())))?;
    f(&c, &w).ok()
}

fn fit(hwnd: HWND) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
        view(|c, _| c.SetBounds(r));
    }
}

/// While minimised nothing is drawn and the engine gives memory back; the music keeps playing.
fn set_visible(on: bool) {
    view(|c, w| unsafe {
        c.SetIsVisible(on)?;
        let level = if on { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW };
        w.cast::<ICoreWebView2_19>()?.SetMemoryUsageTargetLevel(level)
    });
}

fn set_full_screen(hwnd: HWND, on: bool) {
    unsafe {
        if on {
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetWindowPlacement(hwnd, &mut wp).is_err()
                || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
            {
                return;
            }
            BEFORE_FULL.set(Some(wp));
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
        } else if let Some(wp) = BEFORE_FULL.take() {
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            let _ = SetWindowPlacement(hwnd, &wp);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SIZE if wp.0 as u32 == SIZE_MINIMIZED => set_visible(false),
            WM_SIZE => {
                fit(hwnd);
                set_visible(true);
            }
            WM_MOVE => {
                view(|c, _| c.NotifyParentWindowPositionChanged());
            }
            WM_SETFOCUS => {
                view(|c, _| c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC));
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_CLOSE => {
                save_placement(hwnd);
                if let Some(v) = VIEW.take() {
                    let _ = v.controller.Close();
                }
                let _ = DestroyWindow(hwnd);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

/// Host of an http(s) address, or None for anything else.
fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Sign-in and music pages stay in this window; other links open in the normal browser.
fn stays_inside(url: &str) -> bool {
    host(url).is_some_and(|h| h == "music.youtube.com" || h == "accounts.google.com" || h == "accounts.youtube.com")
}

fn start_url() -> String {
    std::env::args().nth(1).filter(|u| u.starts_with(HOME)).unwrap_or_else(|| HOME.into())
}

fn create_window() -> Result<HWND> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&class);
        let scale = GetDpiForSystem() as f32 / 96.0;
        let (w, h) = ((1100.0 * scale) as i32, (720.0 * scale) as i32);
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), CLASS, w!("YouTube Music"), style, CW_USEDEFAULT, CW_USEDEFAULT, w, h, None, None,
            Some(module.into()), None,
        )?;
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        let mut show = SW_SHOWNORMAL;
        if let Some(p) = load_placement() {
            let wp = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                rcNormalPosition: RECT { left: p.left, top: p.top, right: p.right, bottom: p.bottom },
                showCmd: SW_HIDE.0 as u32,
                ..Default::default()
            };
            let _ = SetWindowPlacement(hwnd, &wp);
            if p.maximized {
                show = SW_SHOWMAXIMIZED;
            }
        }
        let _ = ShowWindow(hwnd, show);
        Ok(hwnd)
    }
}

fn create_view(hwnd: HWND) -> std::result::Result<(), Error> {
    let data = HSTRING::from(dir("LOCALAPPDATA").join("music-profile").as_os_str());
    let options = CoreWebView2EnvironmentOptions::default();
    // Opening a song plays it, without a second click on Play.
    unsafe { options.set_additional_browser_arguments("--autoplay-policy=no-user-gesture-required".into()) };
    let options: ICoreWebView2EnvironmentOptions = options.into();

    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |done| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, &options, &done).map_err(Error::WindowsError)
        }),
        Box::new(move |code, env| {
            code?;
            let _ = tx.send(env);
            Ok(())
        }),
    )?;
    let env = rx.recv().ok().flatten().ok_or(Error::SendError)?;

    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |done| unsafe { env.CreateCoreWebView2Controller(hwnd, &done).map_err(Error::WindowsError) }),
        Box::new(move |code, controller| {
            code?;
            let _ = tx.send(controller);
            Ok(())
        }),
    )?;
    let controller = rx.recv().ok().flatten().ok_or(Error::SendError)?;
    set_up(hwnd, controller).map_err(Error::WindowsError)
}

fn set_up(hwnd: HWND, controller: ICoreWebView2Controller) -> Result<()> {
    unsafe {
        let web = controller.CoreWebView2()?;
        let settings = web.Settings()?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        // No white flash before the page has loaded.
        if let Ok(c) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 3, G: 3, B: 3 });
        }

        let mut token = 0;
        web.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    let mut title = PWSTR::null();
                    web.DocumentTitle(&mut title)?;
                    let _ = SetWindowTextW(hwnd, &HSTRING::from(take_pwstr(title)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |web, args| {
                let (Some(web), Some(args)) = (web, args) else { return Ok(()) };
                let mut url = PWSTR::null();
                args.Uri(&mut url)?;
                let url = take_pwstr(url);
                args.SetHandled(true)?;
                if stays_inside(&url) {
                    web.Navigate(&HSTRING::from(url))?;
                } else if host(&url).is_some() {
                    ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    let mut on = BOOL(0);
                    web.ContainsFullScreenElement(&mut on)?;
                    set_full_screen(hwnd, on.as_bool());
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |web, args| {
                let (Some(web), Some(args)) = (web, args) else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    web.Reload()?;
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.Navigate(&HSTRING::from(start_url()))?;
        VIEW.set(Some(View { controller, web }));
        fit(hwnd);
        set_visible(!IsIconic(hwnd).as_bool());
        view(|c, _| c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC));
    }
    Ok(())
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(APP_ID);
        let _mutex = CreateMutexW(None, false, w!("Local\\nightrust-music-single"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(CLASS, None) {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            return;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(hwnd) = create_window() else { return };
        if let Err(e) = create_view(hwnd) {
            // Closing the window while it was still loading is not an error.
            if IsWindow(Some(hwnd)).as_bool() {
                let text = format!("YouTube Music could not start.\n\n{e:?}\n\nIt needs the Microsoft Edge WebView2 Runtime.");
                MessageBoxW(Some(hwnd), &HSTRING::from(text), w!("YouTube Music"), MB_ICONERROR);
            }
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_music_and_sign_in_stay_inside() {
        assert!(stays_inside("https://music.youtube.com/watch?v=x"));
        assert!(stays_inside("https://accounts.google.com/signin"));
        assert!(!stays_inside("https://www.youtube.com/watch?v=x"));
        assert!(!stays_inside("https://music.youtube.com.evil.example/"));
        assert!(!stays_inside("https://music.youtube.com@evil.example/"));
        assert_eq!(host("file:///C:/Windows/notepad.exe"), None);
        assert_eq!(host("ms-settings:display"), None);
    }
}
