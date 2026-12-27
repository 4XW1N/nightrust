//! The music player on the left of the window: Spotify's or YouTube Music's own site, on the WebView2
//! engine that ships with Windows. nightrust reads what it plays through Windows' media controls, like
//! any other player. Everything here runs on the main thread, and callbacks only report a `Notice`.
use crate::config::Service;
use std::cell::{Cell, RefCell};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{E_POINTER, HWND, RECT};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SW_SHOWNORMAL, SetTimer};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

pub enum Notice {
    Ready,
    Failed(String),
    /// A video went full screen, or came back.
    FullScreen(bool),
    /// The ad blocker could not be started.
    NoBlocker,
    /// The engine itself stopped; the view has to be opened again.
    Stopped,
}
type Notify = fn(Notice);

struct View {
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static OPENING: Cell<bool> = const { Cell::new(false) };
    static CHOSEN: Cell<Service> = const { Cell::new(Service::YouTubeMusic) };
    static LATER: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

fn view<R>(f: impl FnOnce(&ICoreWebView2Controller, &ICoreWebView2) -> Result<R>) -> Option<R> {
    // Cloned out first: WebView2 calls can send messages straight back to our windows.
    let (c, w) = VIEW.with_borrow(|v| v.as_ref().map(|v| (v.controller.clone(), v.web.clone())))?;
    f(&c, &w).ok()
}

/// Starts loading the player unless it is already there. Ends in `Ready` or `Failed`.
pub fn open(hwnd: HWND, service: Service, block: bool, notify: Notify) {
    if OPENING.get() || VIEW.with_borrow(|v| v.is_some()) {
        return;
    }
    OPENING.set(true);
    CHOSEN.set(service);
    let fail = move |e: windows::core::Error| {
        OPENING.set(false);
        notify(Notice::Failed(e.to_string()));
    };
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let data = HSTRING::from(base.join("nightrust").join("music-profile").as_os_str());
    let options = CoreWebView2EnvironmentOptions::default();
    // Opening a song plays it, without a second click on Play. Videos are drawn as part of the page: in a
    // display plane of their own they can flash through the lyrics and glow drawn on top.
    let flags = "--autoplay-policy=no-user-gesture-required --disable-direct-composition-video-overlays";
    unsafe {
        options.set_additional_browser_arguments(flags.into());
        options.set_are_browser_extensions_enabled(true);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();

    let on_view = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, controller| {
        let done = code.and_then(|_| set_up(controller.ok_or(E_POINTER)?, block, notify));
        match done {
            Ok(()) => {
                OPENING.set(false);
                notify(Notice::Ready);
            }
            Err(e) => fail(e),
        }
        Ok(())
    }));
    let on_engine = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, env| {
        let next = code.and_then(|_| unsafe {
            let env: ICoreWebView2Environment = env.ok_or(E_POINTER)?;
            env.CreateCoreWebView2Controller(hwnd, &on_view)
        });
        if let Err(e) = next {
            fail(e);
        }
        Ok(())
    }));
    if let Err(e) = unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, &options, &on_engine) } {
        fail(e);
    }
}

fn set_up(controller: ICoreWebView2Controller, block: bool, notify: Notify) -> Result<()> {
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
                    notify(Notice::FullScreen(on.as_bool()));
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
                    notify(Notice::Stopped);
                }
                Ok(())
            })),
            &mut token,
        )?;
        VIEW.set(Some(View { controller, web: web.clone() }));
        // The blocker has to be ready before the page, or the first ads get through.
        blocker(&web, block, move |state| {
            if state == Blocker::Missing {
                notify(Notice::NoBlocker);
            }
            let home = move || go(chosen());
            if state == Blocker::Added { later(home) } else { home() }
        });
    }
    Ok(())
}

fn chosen() -> Service {
    CHOSEN.get()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Blocker {
    Off,
    On,
    /// Just added: it still has to set up its rules.
    Added,
    Missing,
}

/// Turns uBlock Origin Lite on or off, adding it to the player's profile the first time. `done` always runs.
fn blocker(web: &ICoreWebView2, on: bool, done: impl FnOnce(Blocker) + 'static) {
    let missing = if on { Blocker::Missing } else { Blocker::Off };
    let profile = unsafe { web.cast::<ICoreWebView2_13>().and_then(|w| w.Profile()) }
        .and_then(|p| p.cast::<ICoreWebView2Profile7>());
    let Ok(profile) = profile else { return done(missing) };
    let done = std::rc::Rc::new(Cell::new(Some(done)));
    let finish = {
        let done = done.clone();
        move |state| {
            if let Some(done) = done.take() {
                done(state);
            }
        }
    };
    let (listed, adder) = (finish.clone(), profile.clone());
    let on_list = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |code, list| {
        let step = code.and_then(|_| unsafe {
            if let Some(found) = find_blocker(&list.ok_or(E_POINTER)?)? {
                let end = listed.clone();
                return found.Enable(on, &BrowserExtensionEnableCompletedHandler::create(Box::new(move |code| {
                    end(if code.is_err() { missing } else if on { Blocker::On } else { Blocker::Off });
                    Ok(())
                })));
            }
            if !on {
                listed(Blocker::Off);
                return Ok(());
            }
            let folder = std::env::current_exe().unwrap_or_default().with_file_name("adblock");
            let end = listed.clone();
            adder.AddBrowserExtension(
                &HSTRING::from(folder.as_os_str()),
                &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |code, _| {
                    end(if code.is_ok() { Blocker::Added } else { Blocker::Missing });
                    Ok(())
                })),
            )
        });
        if step.is_err() {
            listed(missing);
        }
        Ok(())
    }));
    if unsafe { profile.GetBrowserExtensions(&on_list) }.is_err() {
        finish(missing);
    }
}

fn find_blocker(list: &ICoreWebView2BrowserExtensionList) -> Result<Option<ICoreWebView2BrowserExtension>> {
    unsafe {
        let mut n = 0;
        list.Count(&mut n)?;
        for i in 0..n {
            let e = list.GetValueAtIndex(i)?;
            let mut name = PWSTR::null();
            e.Name(&mut name)?;
            if take_pwstr(name).starts_with("uBlock Origin") {
                return Ok(Some(e));
            }
        }
        Ok(None)
    }
}

/// Switches the blocker and reloads the page, which is when it takes effect.
pub fn block_ads(on: bool, notify: Notify) {
    view(|_, w| {
        blocker(w, on, move |state| {
            if state == Blocker::Missing {
                return notify(Notice::NoBlocker);
            }
            later(|| {
                view(|_, w| unsafe { w.Reload() });
            });
        });
        Ok(())
    });
}

/// Runs `f` on this thread once the blocker has had time to set up.
fn later(f: impl FnOnce() + 'static) {
    unsafe extern "system" fn run(_: HWND, _: u32, id: usize, _: u32) {
        let _ = unsafe { KillTimer(None, id) };
        for f in LATER.take() {
            f();
        }
    }
    LATER.with_borrow_mut(|l| l.push(Box::new(f)));
    unsafe { SetTimer(None, 0, 3000, Some(run)) };
}

pub fn go(service: Service) {
    CHOSEN.set(service);
    view(|_, w| unsafe { w.Navigate(&HSTRING::from(service.home())) });
}

pub fn fit(r: RECT) {
    view(|c, _| unsafe { c.SetBounds(r) });
}

/// While hidden nothing is drawn and the engine gives memory back; the music keeps playing.
pub fn set_visible(on: bool) {
    view(|c, w| unsafe {
        c.SetIsVisible(on)?;
        let level = if on { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW };
        w.cast::<ICoreWebView2_19>()?.SetMemoryUsageTargetLevel(level)
    });
}

pub fn moved() {
    view(|c, _| unsafe { c.NotifyParentWindowPositionChanged() });
}

pub fn focus() {
    view(|c, _| unsafe { c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) });
}

pub fn close() {
    if let Some(v) = VIEW.take() {
        let _ = unsafe { v.controller.Close() };
    }
}

/// Host of an http(s) address, or None for anything else.
fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Links that want a new window: sign-in and music pages stay here, others open in the normal browser.
fn stays_inside(url: &str) -> bool {
    const INSIDE: [&str; 6] = [
        "music.youtube.com", "accounts.google.com", "accounts.youtube.com",
        "open.spotify.com", "accounts.spotify.com", "challenge.spotify.com",
    ];
    host(url).is_some_and(|h| INSIDE.contains(&h.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_music_and_sign_in_stay_inside() {
        for service in [Service::Spotify, Service::YouTubeMusic] {
            assert!(stays_inside(service.home()));
        }
        assert!(stays_inside("https://music.youtube.com/watch?v=x"));
        assert!(stays_inside("https://accounts.google.com/signin"));
        assert!(stays_inside("https://accounts.spotify.com/en/login"));
        assert!(!stays_inside("https://www.youtube.com/watch?v=x"));
        assert!(!stays_inside("https://music.youtube.com.evil.example/"));
        assert!(!stays_inside("https://open.spotify.com@evil.example/"));
        assert_eq!(host("file:///C:/Windows/notepad.exe"), None);
        assert_eq!(host("ms-settings:display"), None);
    }
}
