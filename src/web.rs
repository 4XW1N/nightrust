//! The WebView2 engine that ships with Windows. For Spotify it shows Spotify's own site, read through
//! Windows' media controls like any other player. For YouTube Music it stays hidden and holds one small
//! page (player.html) that only plays songs and fetches lists; it is seen just for signing in.
//! Everything here runs on the main thread, and callbacks only report a `Notice`.
use crate::config::Service;
use std::cell::{Cell, RefCell};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{E_POINTER, HWND, RECT};
use windows::Win32::UI::Shell::{SHCreateMemStream, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SW_SHOWNORMAL, SetTimer};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

pub enum Notice {
    /// Spotify's sound got stuck, or moves again.
    Still(bool),
    Ready,
    Failed(String),
    /// A video went full screen, or came back.
    FullScreen(bool),
    /// The ad blocker could not be started.
    NoBlocker,
    /// The engine itself stopped; the view has to be opened again.
    Stopped,
    /// The YouTube Music page says something, as JSON.
    Message(String),
    /// Google's sign-in is done; the page can come back.
    SignedIn,
    /// The cookie of the user's Spotify sign-in, asked for with `session`. Only session.rs may store it. Never to be shown.
    Session(String),
    /// The YouTube Music page crashed and has to be loaded again.
    Crashed,
}
type Notify = fn(Notice);

/// Tells us when the sound of Spotify's own page is stuck.
const SOUND: &str = include_str!("sound.js");
/// Our own page, at an address on YouTube Music so it may use the service and its sign-in.
const PAGE: &str = "https://music.youtube.com/nightrust";
const PAGE_HTML: &str = include_str!("player.html");
const SIGN_IN: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&uilel=3&passive=true\
    &continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26hl%3Den\
    %26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";
/// Requests the YouTube Music page never needs.
const ADS: [&str; 6] = [
    "*://*.doubleclick.net/*",
    "*://*.googlesyndication.com/*",
    "*://*.googleadservices.com/*",
    "*://*.google.com/pagead/*",
    "*://www.youtube.com/pagead/*",
    "*://www.youtube.com/api/stats/ads*",
];
/// Takes the advertisements out of what YouTube's player is told to play.
const NO_ADS: &str = r#"if (/(^|\.)youtube\.com$/.test(location.hostname)) {
    const clean = o => {
        if (o && typeof o === 'object') for (const p of [o, o.playerResponse]) if (p) { delete p.adPlacements; delete p.playerAds; delete p.adSlots; }
        return o;
    };
    const parse = JSON.parse, json = Response.prototype.json;
    JSON.parse = function (...a) { return clean(parse.apply(this, a)); };
    Response.prototype.json = async function () { return clean(await json.call(this)); };
}"#;
/// Plays songs and reads lists through Spotify's hidden page.
const SPOTIFY: &str = include_str!("spotify.js");
const SPOTIFY_SIGN_IN: &str = "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";
/// What Windows answers while an engine with other options still holds the profile.
const BUSY: i32 = 0x8007139Fu32 as i32;

struct View {
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static OPENING: Cell<bool> = const { Cell::new(false) };
    static CHOSEN: Cell<Service> = const { Cell::new(Service::YouTubeMusic) };
    /// Whether NightRust draws the player and the page stays hidden.
    static BUILT_IN: Cell<bool> = const { Cell::new(true) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Whether the YouTube Music page has played something since it was loaded.
    static PLAYED: Cell<bool> = const { Cell::new(false) };
    static SIGNING_IN: Cell<bool> = const { Cell::new(false) };
    static LATER: RefCell<Vec<(usize, Box<dyn FnOnce()>)>> = const { RefCell::new(Vec::new()) };
}

fn view<R>(f: impl FnOnce(&ICoreWebView2Controller, &ICoreWebView2) -> Result<R>) -> Option<R> {
    // Cloned out first: WebView2 calls can send messages straight back to our windows.
    let (c, w) = VIEW.with_borrow(|v| v.as_ref().map(|v| (v.controller.clone(), v.web.clone())))?;
    f(&c, &w).ok()
}

/// Says what the window is for, also when no page gets opened.
pub fn choose(service: Service, built_in: bool) {
    CHOSEN.set(service);
    BUILT_IN.set(built_in);
}

/// Starts loading the player unless it is already there. Ends in `Ready` or `Failed`.
pub fn open(hwnd: HWND, service: Service, built_in: bool, block: bool, notify: Notify) {
    if is_open() {
        return;
    }
    OPENING.set(true);
    choose(service, built_in);
    SIGNING_IN.set(false);
    start(hwnd, service, block, notify, 40);
}

fn start(hwnd: HWND, service: Service, block: bool, notify: Notify, tries: u32) {
    let fail = move |e: windows::core::Error| {
        // After a change of service the engine before this one needs a moment to go.
        if e.code().0 == BUSY && tries > 0 {
            return later(300, move || start(hwnd, service, block, notify, tries - 1));
        }
        OPENING.set(false);
        notify(Notice::Failed(e.to_string()));
    };
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let data = HSTRING::from(base.join("nightrust").join("music-profile").as_os_str());
    let options = CoreWebView2EnvironmentOptions::default();
    // Opening a song plays it, without a second click on Play. Videos are drawn as part of the page: in a
    // display plane of their own they can flash through the lyrics and glow drawn on top.
    let flags = match service {
        // Media keys are answered by NightRust itself. Nobody sees this page, so it does without fast
        // drawing and fast scripts, which cost over 80 MB.
        Service::Spotify if BUILT_IN.get() => {
            "--autoplay-policy=no-user-gesture-required --disable-background-timer-throttling \
             --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
             --renderer-process-limit=1 --in-process-gpu --disable-gpu --enable-low-end-device-mode \
             --num-raster-threads=1 --js-flags=--max-old-space-size=160,--optimize-for-size,--lite-mode \
             --disable-features=BackForwardCache,SpareRendererForSitePerProcess,HardwareMediaKeyHandling"
        }
        Service::Spotify => {
            // Its own page must keep feeding the sound while the window is hidden or covered.
            "--autoplay-policy=no-user-gesture-required --disable-direct-composition-video-overlays \
             --disable-background-timer-throttling --disable-renderer-backgrounding \
             --disable-backgrounding-occluded-windows"
        }
        // One small page needs few processes. Media keys are answered by NightRust itself.
        Service::YouTubeMusic => {
            "--autoplay-policy=no-user-gesture-required --renderer-process-limit=1 --in-process-gpu \
             --js-flags=--max-old-space-size=96 \
             --disable-features=BackForwardCache,SpareRendererForSitePerProcess,HardwareMediaKeyHandling"
        }
    };
    unsafe {
        options.set_additional_browser_arguments(flags.into());
        options.set_are_browser_extensions_enabled(!BUILT_IN.get());
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();

    let on_view = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, controller| {
        let done = code.and_then(|_| set_up(controller.ok_or(E_POINTER)?, service, block, notify));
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

fn set_up(controller: ICoreWebView2Controller, service: Service, block: bool, notify: Notify) -> Result<()> {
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
                    if BUILT_IN.get() {
                        notify(Notice::Crashed);
                    } else {
                        web.Reload()?;
                    }
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    notify(Notice::Stopped);
                }
                Ok(())
            })),
            &mut token,
        )?;
        if service == Service::YouTubeMusic {
            set_up_page(&web, block, notify)?;
            VIEW.set(Some(View { controller, web }));
            load_page();
            return Ok(());
        }
        if BUILT_IN.get() {
            web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(SPOTIFY), None)?;
            lighten(&web, block)?;
            listen(&web, |from| host(from).as_deref() == Some("open.spotify.com"), notify)?;
            VIEW.set(Some(View { controller, web }));
            load_page();
            return Ok(());
        }
        web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(SOUND), None)?;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let (mut from, mut json) = (PWSTR::null(), PWSTR::null());
                args.Source(&mut from)?;
                if host(&take_pwstr(from)).as_deref() == Some("open.spotify.com") {
                    args.WebMessageAsJson(&mut json)?;
                    let said: serde_json::Value = serde_json::from_str(&take_pwstr(json)).unwrap_or_default();
                    if let Some(still) = said["still"].as_bool() {
                        notify(Notice::Still(still));
                    }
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
            let home = || {
                view(|_, w| w.Navigate(&HSTRING::from(Service::Spotify.home())));
            };
            if state == Blocker::Added { later(3000, home) } else { home() }
        });
    }
    Ok(())
}

/// Scripts Spotify's hidden page can play without.
const EXTRAS: [&str; 6] = [
    "https://www.googletagmanager.com/*", "https://www.google-analytics.com/*", "https://cdn.cookielaw.org/*",
    "https://www.gstatic.com/cv/js/sender/*", "https://www.gstatic.com/cast/*", "https://www.gstatic.com/eureka/*",
];

/// Spotify's check for robots, which runs in a process of its own.
const CHECK: [&str; 2] = ["https://www.google.com/recaptcha/*", "https://www.recaptcha.net/recaptcha/*"];

/// Spotify's hidden page gets an empty picture for each cover, as NightRust loads those itself and
/// the page would keep them all in memory. An empty one, because a refused one changes the address read
/// from the page. Statistics, the cookie banner and casting come back empty too, and with `no_check` its
/// check for robots is refused. Adverts are left alone, and so is its sign-in, which is seen.
fn lighten(web: &ICoreWebView2, no_check: bool) -> Result<()> {
    const EMPTY: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\0\0\0!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    unsafe {
        let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
        for f in ["https://*.scdn.co/*", "https://*.spotifycdn.com/*"] {
            web.AddWebResourceRequestedFilter(&HSTRING::from(f), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE)?;
        }
        let check: &[&str] = if no_check { &CHECK } else { &[] };
        for f in EXTRAS.iter().chain(check) {
            web.AddWebResourceRequestedFilter(&HSTRING::from(*f), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT)?;
        }
        let mut token = 0;
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args.filter(|_| !SIGNING_IN.get()) else { return Ok(()) };
                let mut kind = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut kind)?;
                let (body, headers) = if kind == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
                    (EMPTY, w!("Content-Type: image/gif\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"))
                } else {
                    (&b";"[..], w!("Content-Type: text/javascript\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"))
                };
                let mut url = PWSTR::null();
                args.Request()?.Uri(&mut url)?;
                // Refused, so the page knows it is missing instead of waiting for it.
                let (code, why) = if take_pwstr(url).contains("/recaptcha/") { (403, w!("Forbidden")) } else { (200, w!("OK")) };
                let body = SHCreateMemStream(Some(body));
                args.SetResponse(&env.CreateWebResourceResponse(body.as_ref(), code, why, headers)?)
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Serves our page, listens to it, keeps ads out and notices when signing in is done.
fn set_up_page(web: &ICoreWebView2, block: bool, notify: Notify) -> Result<()> {
    unsafe {
        web.Settings()?.SetAreDefaultContextMenusEnabled(false)?;
        let mut token = 0;
        let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
        // This kind of filter also covers the player's own frame.
        let filters = web.cast::<ICoreWebView2_22>()?;
        let ads: &[&str] = if block { &ADS } else { &[] };
        for f in [&*format!("{PAGE}*")].iter().chain(ads) {
            filters.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &HSTRING::from(*f),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        }
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut url = PWSTR::null();
                args.Request()?.Uri(&mut url)?;
                let answer = if take_pwstr(url).starts_with(PAGE) {
                    let body = SHCreateMemStream(Some(PAGE_HTML.as_bytes()));
                    env.CreateWebResourceResponse(body.as_ref(), 200, w!("OK"), w!("Content-Type: text/html; charset=utf-8"))?
                } else {
                    env.CreateWebResourceResponse(None, 403, w!("Blocked"), w!(""))?
                };
                args.SetResponse(&answer)
            })),
            &mut token,
        )?;
        if block {
            web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(NO_ADS), None)?;
        }
        listen(web, |from| from.starts_with(PAGE), notify)?;
    }
    Ok(())
}

/// Passes on what the hidden page says, and notices when signing in is done.
fn listen(web: &ICoreWebView2, trusted: fn(&str) -> bool, notify: Notify) -> Result<()> {
    unsafe {
        let mut token = 0;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let (mut from, mut json) = (PWSTR::null(), PWSTR::null());
                args.Source(&mut from)?;
                if trusted(&take_pwstr(from)) {
                    args.WebMessageAsJson(&mut json)?;
                    notify(Notice::Message(take_pwstr(json)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut url = PWSTR::null();
                args.Uri(&mut url)?;
                let url = take_pwstr(url);
                // Spotify's own site is also the hidden page, so there it only counts while signing in.
                let done = match CHOSEN.get() {
                    Service::YouTubeMusic => leads_home(&url),
                    Service::Spotify => SIGNING_IN.get() && host(&url).as_deref() == Some("open.spotify.com"),
                };
                if done {
                    args.SetCancel(true)?;
                    notify(Notice::SignedIn);
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Whether an address is YouTube's own site, where Google's sign-in ends.
fn leads_home(url: &str) -> bool {
    let path = url.splitn(4, '/').nth(3).unwrap_or("");
    match host(url).as_deref() {
        Some("music.youtube.com") => !url.starts_with(PAGE),
        Some("www.youtube.com") => path.is_empty() || path.starts_with('?'),
        _ => false,
    }
}

/// (Re)loads the hidden page. The site's service worker would answer in its place, so it is bypassed.
pub fn load_page() {
    SIGNING_IN.set(false);
    PLAYED.set(false);
    apply_visible();
    if CHOSEN.get() == Service::Spotify {
        view(|_, w| unsafe { w.Navigate(&HSTRING::from(Service::Spotify.home())) });
        return;
    }
    view(|_, w| unsafe {
        w.CallDevToolsProtocolMethod(w!("Network.enable"), w!("{}"), None)?;
        let ready = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| {
            view(|_, w| w.Navigate(&HSTRING::from(PAGE)));
            Ok(())
        }));
        w.CallDevToolsProtocolMethod(w!("Network.setBypassServiceWorker"), w!("{\"bypass\":true}"), &ready)
    });
}

pub fn send(message: &serde_json::Value) {
    view(|_, w| unsafe { w.PostWebMessageAsJson(&HSTRING::from(message.to_string())) });
}

/// Opens the service's sign-in, which ends in `SignedIn`.
pub fn sign_in() {
    let to = if CHOSEN.get() == Service::Spotify { SPOTIFY_SIGN_IN } else { SIGN_IN };
    SIGNING_IN.set(view(|_, w| unsafe { w.Navigate(&HSTRING::from(to)) }).is_some());
}

pub fn signing_in() -> bool {
    SIGNING_IN.get()
}

/// Forgets this service's account and starts the page again. The other service's sign-in stays.
pub fn sign_out() {
    let sites: &[&str] = if CHOSEN.get() == Service::Spotify { &["spotify.com"] } else { &["youtube.com", "google.com"] };
    view(|_, w| unsafe {
        let jar = w.cast::<ICoreWebView2_2>()?.CookieManager()?;
        let from = jar.clone();
        let on_list = GetCookiesCompletedHandler::create(Box::new(move |code, list| {
            code?;
            let list = list.ok_or(E_POINTER)?;
            let mut n = 0;
            list.Count(&mut n)?;
            for i in 0..n {
                let c = list.GetValueAtIndex(i)?;
                let mut domain = PWSTR::null();
                c.Domain(&mut domain)?;
                let domain = take_pwstr(domain);
                let domain = domain.trim_start_matches('.');
                if sites.iter().any(|d| domain == *d || domain.ends_with(&format!(".{d}"))) {
                    jar.DeleteCookie(&c)?;
                }
            }
            load_page();
            Ok(())
        }));
        from.GetCookies(PCWSTR::null(), &on_list)
    });
}

/// Reads Spotify's sign-in cookie, for direct.rs. Ends in `Session` if there is one.
pub fn session(notify: Notify) {
    view(|_, w| unsafe {
        let jar = w.cast::<ICoreWebView2_2>()?.CookieManager()?;
        let on_list = GetCookiesCompletedHandler::create(Box::new(move |code, list| {
            code?;
            let list = list.ok_or(E_POINTER)?;
            let mut n = 0;
            list.Count(&mut n)?;
            for i in 0..n {
                let c = list.GetValueAtIndex(i)?;
                let (mut name, mut value) = (PWSTR::null(), PWSTR::null());
                c.Name(&mut name)?;
                if take_pwstr(name) == "sp_dc" {
                    c.Value(&mut value)?;
                    notify(Notice::Session(take_pwstr(value)));
                    break;
                }
            }
            Ok(())
        }));
        jar.GetCookies(w!("https://open.spotify.com"), &on_list)
    });
}

/// Whether NightRust draws the player for the page the engine was opened for.
pub fn built_in() -> bool {
    BUILT_IN.get()
}

/// The service the engine was opened for.
pub fn chosen() -> Service {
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
            later(3000, || {
                view(|_, w| unsafe { w.Reload() });
            });
        });
        Ok(())
    });
}

/// Runs `f` on this thread after a while.
fn later(ms: u32, f: impl FnOnce() + 'static) {
    unsafe extern "system" fn run(_: HWND, _: u32, id: usize, _: u32) {
        let _ = unsafe { KillTimer(None, id) };
        let f = LATER.with_borrow_mut(|l| l.iter().position(|(i, _)| *i == id).map(|n| l.swap_remove(n).1));
        if let Some(f) = f {
            f();
        }
    }
    let id = unsafe { SetTimer(None, 0, ms, Some(run)) };
    LATER.with_borrow_mut(|l| l.push((id, Box::new(f))));
}

pub fn fit(r: RECT) {
    let hidden_spotify = BUILT_IN.get() && CHOSEN.get() == Service::Spotify && !SIGNING_IN.get();
    view(|c, _| unsafe {
        // In a narrow window Spotify leaves out what we read, so its page is made smaller instead.
        let zoom = if hidden_spotify { ((r.right - r.left) as f64 / 1300.0).clamp(0.3, 1.0) } else { 1.0 };
        c.SetZoomFactor(zoom)?;
        c.SetBounds(r)
    });
}

/// While hidden nothing is drawn and the engine gives memory back; the music keeps playing.
pub fn set_visible(on: bool) {
    SHOWN.set(on);
    apply_visible();
}

/// The first song plays: from here on the YouTube Music page can do without being visible.
pub fn played() {
    if !PLAYED.replace(true) {
        apply_visible();
    }
}

fn apply_visible() {
    // The engine loads no sound in a page that was hidden all along. Until the first song plays the
    // page counts as visible, though the library covers it.
    // Spotify's songs are read from its page, which only fills in its lists while it is visible.
    let on = SHOWN.get() || (BUILT_IN.get() && (CHOSEN.get() == Service::Spotify || !PLAYED.get()));
    view(|c, w| unsafe {
        c.SetIsVisible(on)?;
        // Spotify's page can stop feeding the sound when its memory is taken away.
        let level = if on || CHOSEN.get() == Service::Spotify { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW };
        w.cast::<ICoreWebView2_19>()?.SetMemoryUsageTargetLevel(level)
    });
}

pub fn moved() {
    view(|c, _| unsafe { c.NotifyParentWindowPositionChanged() });
}

pub fn focus() {
    view(|c, _| unsafe { c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) });
}

/// Whether there is a page, or one on its way.
pub fn is_open() -> bool {
    OPENING.get() || VIEW.with_borrow(|v| v.is_some())
}

pub fn close() {
    SIGNING_IN.set(false);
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
    fn signing_in_ends_at_youtube() {
        assert!(leads_home("https://music.youtube.com/"));
        assert!(leads_home("https://www.youtube.com/"));
        assert!(leads_home("https://www.youtube.com/?app=desktop"));
        assert!(!leads_home(PAGE));
        assert!(!leads_home("https://www.youtube.com/signin?next=https%3A%2F%2Fmusic.youtube.com%2F"));
        assert!(!leads_home("https://accounts.google.com/signin?continue=https://music.youtube.com/"));
    }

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
