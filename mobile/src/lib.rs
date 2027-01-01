//! NightRust for phones and tablets. It finds and plays music from YouTube Music and Spotify through a hidden
//! page, or on Android follows Spotify's own app, and shows the song full screen.
//! Lyrics, styles, colours and cover search are the same files the Windows app uses.
#![allow(dead_code)]

/// The shared settings ask for this when the tests run on Windows.
#[cfg(windows)]
mod motion {
    pub fn wanted_by_windows() -> bool {
        true
    }
}
#[path = "../../src/artwork.rs"]
mod artwork;
#[cfg(target_os = "android")]
mod android;
mod drop;
#[path = "../../src/config.rs"]
mod config;
#[path = "../../src/icons.rs"]
mod icons;
#[cfg(any(target_os = "ios", target_os = "macos", test))]
mod ios;
#[path = "../../src/lyrics.rs"]
mod lyrics;
#[path = "../../src/look.rs"]
mod look;
mod media;
#[path = "../../src/menu.rs"]
mod menu;
#[path = "../../src/music.rs"]
mod music;
mod package;
mod painter;
mod player;
#[path = "../../src/reveal.rs"]
mod reveal;
#[path = "../../src/styles.rs"]
mod styles;
mod thumbs;
#[path = "../../src/update.rs"]
mod update;
/// The Windows app asks its engine to hide the page once this is called; here it always stays as it is.
mod web {
    pub fn played() {}
}

use player::Player;
use std::cell::RefCell;

thread_local! {
    // Every call comes from the main thread.
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Player) -> T) -> Option<T> {
    PLAYER.with_borrow_mut(|p| p.as_mut().map(f))
}

// ---- the built-in player ----

/// Gives a page the `chrome.webview` that the shared scripts talk through. `KEY` proves to Engine.java
/// that a message comes from our script and not from another frame.
const BRIDGE: &str = r#"(() => {
    if (window.__nr) return;
    const ears = [], host = window.NightRustHost;
    const webview = {postMessage: m => host.say('KEY', JSON.stringify(m)), addEventListener: (_, f) => ears.push(f)};
    window.chrome = window.chrome || {};
    window.chrome.webview = webview;
    window.__nr = {hear: m => ears.forEach(f => f({data: m}))};
})();"#;

fn player_page(key: &str) -> String {
    let bridge = format!("<script>{}</script>\n<script>", BRIDGE.replace("KEY", key));
    include_str!("../../src/player.html").replacen("<script>", &bridge, 1)
}
/// Safe to run more than once: only the first run in a page counts.
fn spotify_script(key: &str) -> String {
    format!(
        "if (location.hostname === 'open.spotify.com' && !window.__nr) {{ {}\n{}\n}}",
        BRIDGE.replace("KEY", key),
        include_str!("spotify.js")
    )
}

/// JavaScript for the hidden page, or "reload" when it has to start afresh.
fn script(p: &mut Player) -> String {
    p.music.retry();
    p.music.tick();
    if std::mem::take(&mut p.music.refresh) {
        return "reload".to_string();
    }
    p.music.take_messages().iter().map(|m| format!("window.__nr&&__nr.hear({m});")).collect()
}
/// The service whose hidden page is needed: 0 YouTube Music, 1 Spotify, -1 none yet.
fn wanted(p: &Player) -> i32 {
    let needed = p.shell.side.is_some() || p.music.song().is_some();
    if needed { (p.music.service == config::Service::Spotify) as i32 } else { -1 }
}
/// 1 previous, 3 next, 4 play, 5 pause, for the notification, the lock screen and headsets.
fn command(p: &mut Player, what: i32) {
    use media::Command;
    match what {
        1 => p.music.command(Command::Previous),
        4 => p.music.insist(),
        5 => p.music.set_playing(false),
        _ => p.music.command(Command::Next),
    }
}
/// The built-in player's song: title, artist, length and position, one per line.
fn now(p: &Player) -> Option<String> {
    let line = |s: &str| s.replace(['\n', '\r'], " ");
    p.music.track().map(|t| format!("{}\n{}\n{}\n{}", line(&t.title), line(&t.artist), t.duration, p.music.position()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bridge_comes_before_the_scripts_that_use_it() {
        let page = super::player_page("k1");
        assert!(page.find("host.say('k1'").unwrap() < page.find("const send").unwrap());
        assert_eq!(page.matches("window.__nr = ").count(), 1);
        let s = super::spotify_script("k1");
        assert!(s.find("host.say('k1'").unwrap() < s.find("const send").unwrap());
    }
}
