//! Watches whatever Windows says is playing (Spotify, Apple Music, browsers, ...).
use crate::artwork;
use crate::config::Palette;
use crate::lyrics::{self, Song, Status, Track};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::core::{Interface, Result};

#[derive(Clone)]
pub struct Cover {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone)]
pub struct State {
    pub track: Option<Track>,
    pub playing: bool,
    /// Song position in seconds as of `at`.
    pub position: f32,
    pub at: Instant,
    pub song: Option<Arc<Song>>,
    pub status: Status,
    pub cover: Option<Arc<Cover>>,
    pub palette: Option<Palette>,
    /// This is our own YouTube Music player, which takes its commands directly.
    pub own: bool,
    /// Whether it can jump to another place in the song.
    pub seeks: bool,
}

/// What our own YouTube Music player is doing.
#[derive(Clone)]
pub struct Own {
    pub track: Track,
    pub playing: bool,
    pub position: f32,
    pub at: Instant,
    /// Address of the cover.
    pub art: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Toggle,
    Next,
    Previous,
    /// To this place in the song, in seconds.
    Seek(f32),
}

pub struct Media {
    pub state: Arc<Mutex<State>>,
    pub commands: mpsc::Sender<Command>,
    /// Whether to follow players other than the one in our own window.
    pub others: Arc<AtomicBool>,
    /// Whether our window shows a music site that reports to Windows by itself.
    pub site: Arc<AtomicBool>,
    pub own: Arc<Mutex<Option<Own>>>,
    /// Whether that site's sound is stuck, which Windows does not notice.
    pub still: Arc<AtomicBool>,
}

pub fn start(others: bool) -> Media {
    let others = Arc::new(AtomicBool::new(others));
    let state = Arc::new(Mutex::new(State {
        track: None,
        playing: false,
        position: 0.0,
        at: Instant::now(),
        song: None,
        status: Status::Idle,
        cover: None,
        palette: None,
        own: false,
        seeks: false,
    }));
    let (site, own) = (Arc::new(AtomicBool::new(true)), Arc::new(Mutex::new(None)));
    let still = Arc::new(AtomicBool::new(false));
    let stuck = still.clone();
    let (tx, rx) = mpsc::channel();
    let shared = state.clone();
    let (follow, on_site, ours) = (others.clone(), site.clone(), own.clone());
    std::thread::spawn(move || {
        com_init();
        let mut watcher = Watcher { shared, others: follow, site: on_site, own: ours, manager: None, played: 0.0, last: Instant::now(), cover_tries: 0, still: stuck, stall: Stall::default() };
        loop {
            // Waking early for a command keeps the buttons responsive.
            let command = rx.recv_timeout(Duration::from_millis(250));
            if let Err(mpsc::RecvTimeoutError::Disconnected) = command {
                return;
            }
            if watcher.poll(command.ok()).is_err() {
                // The session went away mid-call, or the media service restarted.
                watcher.manager = None;
                watcher.clear();
            }
        }
    });
    Media { state, commands: tx, others, site, own, still }
}

/// Every thread that decodes pictures or talks to the media service needs this first.
pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

struct Watcher {
    shared: Arc<Mutex<State>>,
    others: Arc<AtomicBool>,
    site: Arc<AtomicBool>,
    own: Arc<Mutex<Option<Own>>>,
    manager: Option<Manager>,
    /// Time spent playing this track, for players that report no position.
    played: f32,
    last: Instant,
    cover_tries: u32,
    still: Arc<AtomicBool>,
    stall: Stall,
}

/// How long the page waits before it calls the sound stuck; the same as in sound.js.
const STILL_AFTER: f32 = 1.5;

/// Song time that passed on the clock but was never heard.
#[derive(Default)]
struct Stall {
    /// When the player last reported its position. A new report is right again by itself.
    stamp: i64,
    lost: f32,
    still: bool,
}

impl Stall {
    /// Seconds to take off a position worked out from the report at `stamp`.
    fn lost(&mut self, stamp: i64, playing: bool, still: bool, dt: f32) -> f32 {
        let began = still && !self.still;
        self.still = still;
        if stamp != self.stamp {
            (self.stamp, self.lost) = (stamp, 0.0);
        } else if playing && still {
            // It had already been stuck for a while when it was noticed.
            self.lost += if began { STILL_AFTER } else { dt.min(5.0) };
        }
        self.lost
    }
}

impl Watcher {
    fn clear(&self) {
        let mut s = self.shared.lock().unwrap();
        s.track = None;
        s.playing = false;
        s.song = None;
        s.cover = None;
        s.palette = None;
        s.status = Status::Idle;
        s.own = false;
        s.seeks = false;
    }

    /// The session to follow: playing beats paused, then our own player, then music apps beat browser tabs, and tabs that
    /// name an album beat plain videos. Ties go to the one Windows calls current.
    fn session(&mut self) -> Result<Option<Session>> {
        if self.manager.is_none() {
            self.manager = Some(Manager::RequestAsync()?.join()?);
        }
        let m = self.manager.as_ref().unwrap();
        let others = self.others.load(Ordering::Relaxed);
        let site = self.site.load(Ordering::Relaxed);
        let session_kind = |s: &Session| session_kind(s, site);
        let mut all: Vec<Session> = m.GetCurrentSession().into_iter().chain(m.GetSessions()?).collect();
        all.retain(|s| match session_kind(s) {
            // What we tell Windows ourselves is no news.
            Ok(Kind::Nightrust) => false,
            Ok(Kind::Own) => true,
            _ => others,
        });
        let rank = |s: &Session| {
            let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|p| p == Playback::Playing);
            let music = match session_kind(s) {
                Ok(Kind::Browser) => {
                    let album = s.TryGetMediaPropertiesAsync().and_then(|p| p.join()).and_then(|p| p.AlbumTitle());
                    album.is_ok_and(|a| !a.is_empty()) as u8
                }
                Ok(Kind::Own) => 4,
                Ok(Kind::Spotify | Kind::YouTubeMusic) => 3,
                _ => 2,
            };
            (playing, music)
        };
        if all.len() < 2 {
            return Ok(all.pop());
        }
        // max_by_key keeps the last of equals, and the current session comes first.
        Ok(all.into_iter().rev().max_by_key(rank))
    }

    fn poll(&mut self, command: Option<Command>) -> Result<()> {
        // Our own player comes first, unless it is paused and something else plays.
        let own = self.own.lock().unwrap().clone();
        if let Some(o) = own.clone().filter(|o| o.playing) {
            self.follow_own(o);
            return Ok(());
        }
        let session = match self.session() {
            Err(_) if own.is_some() => {
                self.manager = None;
                None
            }
            s => s?,
        };
        if let Some(o) = own {
            let playing = |s: &Session| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Playback::Playing);
            if !session.as_ref().is_some_and(playing) {
                self.follow_own(o);
                return Ok(());
            }
        }
        let Some(session) = session else {
            self.clear();
            return Ok(());
        };
        if let Some(c) = command {
            let _ = match c {
                Command::Toggle => session.TryTogglePlayPauseAsync(),
                Command::Next => session.TrySkipNextAsync(),
                Command::Previous => session.TrySkipPreviousAsync(),
                Command::Seek(to) => {
                    let start = session.GetTimelineProperties()?.StartTime()?.Duration;
                    session.TryChangePlaybackPositionAsync(start + (to.max(0.0) as f64 * 1e7) as i64)
                }
            }
            .and_then(|op| op.join());
        }
        let props = session.TryGetMediaPropertiesAsync()?.join()?;
        let line = session.GetTimelineProperties()?;
        let info = session.GetPlaybackInfo()?;
        let playing = info.PlaybackStatus()? == Playback::Playing;
        let rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0) as f32;
        let secs = |d: i64| d as f32 / 1e7;
        let duration = secs(line.EndTime()?.Duration - line.StartTime()?.Duration);
        let track = Track {
            title: props.Title()?.to_string(),
            artist: props.Artist()?.to_string(),
            album: props.AlbumTitle()?.to_string(),
            duration,
        };
        if track.title.is_empty() {
            self.clear();
            return Ok(());
        }

        let now = Instant::now();
        let ours = session_kind(&session, self.site.load(Ordering::Relaxed)) == Ok(Kind::Own);
        let still = ours && self.still.load(Ordering::Relaxed);
        let changed = self.change(&track);
        if matches!(changed, Change::Track) {
            self.played = 0.0;
            self.cover_tries = 0;
        }

        // Players report position only now and then, stamped with when it was true.
        let position = if duration > 0.0 {
            let mut p = secs(line.Position()?.Duration - line.StartTime()?.Duration);
            if playing {
                let ft = unsafe { GetSystemTimePreciseAsFileTime() };
                let clock = ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64;
                let stamp = line.LastUpdatedTime()?.UniversalTime;
                let lost = self.stall.lost(stamp, playing, still, now.duration_since(self.last).as_secs_f32());
                let age = (secs(clock - stamp) - lost).max(0.0);
                if (0.0..duration).contains(&age) {
                    p += age * rate;
                }
            }
            p.min(duration)
        } else {
            // No timeline at all: assume the song started when it first showed up.
            if playing && !still {
                self.played += now.duration_since(self.last).as_secs_f32();
            }
            self.played
        };
        self.last = now;

        let seeks = duration > 0.0 && info.Controls().and_then(|c| c.IsPlaybackPositionEnabled()).unwrap_or(false);
        self.shared.lock().unwrap().seeks = seeks;
        self.report(track, playing && !still, position, now, false, &changed);

        // Cover art also tends to lag behind the title.
        let missing = self.shared.lock().unwrap().cover.is_none();
        if missing && self.cover_tries < 20 {
            self.cover_tries += 1;
            if let Ok(cover) = props.Thumbnail().and_then(|t| read_cover(&t)) {
                let palette = Palette::from_cover(&cover.bgra);
                let cover = Arc::new(cover);
                {
                    let mut s = self.shared.lock().unwrap();
                    s.palette = Some(palette);
                    s.cover = Some(cover.clone());
                }
                self.sharpen(Some(cover));
            } else if self.cover_tries == 20 {
                self.sharpen(None);
            }
        }
        Ok(())
    }

    fn change(&self, track: &Track) -> Change {
        // The duration often arrives a moment after the title, so it alone must not restart the
        // position clock, but it does deserve a better-informed lyrics search.
        match &self.shared.lock().unwrap().track {
            Some(t) if t.title == track.title && t.artist == track.artist => {
                if (t.duration - track.duration).abs() > 1.0 { Change::Duration } else { Change::None }
            }
            _ => Change::Track,
        }
    }

    /// Passes on what is playing, and looks for lyrics when that is something new.
    fn report(&self, track: Track, playing: bool, position: f32, at: Instant, own: bool, changed: &Change) {
        {
            let mut s = self.shared.lock().unwrap();
            (s.playing, s.position, s.at, s.own) = (playing, position, at, own);
            s.seeks |= own;
            if matches!(changed, Change::None) {
                return;
            }
            s.track = Some(track.clone());
            s.song = None;
            s.status = Status::Searching;
            if matches!(changed, Change::Track) {
                s.cover = None;
                s.palette = None;
            }
        }
        self.search(track);
    }

    fn follow_own(&mut self, o: Own) {
        self.last = Instant::now();
        let changed = self.change(&o.track);
        let new = matches!(changed, Change::Track);
        self.report(o.track.clone(), o.playing, o.position, o.at, true, &changed);
        if !new {
            return;
        }
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            com_init();
            let same = |s: &State| s.track.as_ref().is_some_and(|t| t.title == o.track.title && t.artist == o.track.artist);
            let mut cover = artwork::download(&crate::library::sized(&o.art, 1000)).ok();
            // Videos only have a still, so the song's real cover is worth a look.
            let good = cover.as_ref().is_some_and(|c| c.w == c.h && c.w >= 400);
            if !good && same(&shared.lock().unwrap()) {
                cover = artwork::fetch(&o.track, cover.as_ref()).ok().flatten().or(cover);
            }
            let mut s = shared.lock().unwrap();
            if let Some(c) = cover
                && same(&s)
            {
                s.palette = Some(Palette::from_cover(&c.bgra));
                s.cover = Some(Arc::new(c));
            }
        });
    }

    /// Swaps the player's small cover for a large one once it is found. Colours stay as they were.
    fn sharpen(&self, small: Option<Arc<Cover>>) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            com_init();
            // The title and artist, as the reported length can still change.
            let current = || shared.lock().unwrap().track.clone();
            let Some(first) = current() else { return };
            for attempt in 0..3 {
                let Some(track) = current().filter(|t| t.title == first.title && t.artist == first.artist) else {
                    return;
                };
                let result = artwork::fetch(&track, small.as_deref());
                let mut s = shared.lock().unwrap();
                if !s.track.as_ref().is_some_and(|t| t.title == first.title && t.artist == first.artist) {
                    return;
                }
                match result {
                    Ok(Some(big)) => {
                        if s.palette.is_none() {
                            s.palette = Some(Palette::from_cover(&big.bgra));
                        }
                        s.cover = Some(Arc::new(big));
                        return;
                    }
                    Ok(None) => return,
                    Err(_) => {}
                }
                drop(s);
                std::thread::sleep(Duration::from_secs(4 << attempt));
            }
        });
    }

    fn search(&self, track: Track) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            for attempt in 0..4 {
                let result = lyrics::fetch(&track);
                let mut s = shared.lock().unwrap();
                if s.track.as_ref() != Some(&track) {
                    return; // skipped to another song meanwhile
                }
                match result {
                    Ok(Some(song)) => {
                        s.status = Status::Found { word_sync: song.word_sync, loose: song.loose };
                        s.song = Some(Arc::new(song));
                        return;
                    }
                    Ok(None) => {
                        s.status = Status::Missing;
                        return;
                    }
                    Err(_) => s.status = Status::Offline,
                }
                drop(s);
                std::thread::sleep(Duration::from_secs(3 << attempt));
            }
        });
    }
}

#[derive(PartialEq, Debug)]
enum Kind {
    /// The music site in our own window.
    Own,
    /// Our own YouTube Music player, followed without going through Windows.
    Nightrust,
    Spotify,
    YouTubeMusic,
    Browser,
    Other,
}

/// Windows names every app built on WebView2 "msedgewebview2.exe", our own window
/// included, so that name only counts as music while the window is open.
fn session_kind(s: &Session, site: bool) -> Result<Kind> {
    let id = s.SourceAppUserModelId()?.to_string();
    let ours = site
        && id.eq_ignore_ascii_case("msedgewebview2.exe")
        && unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(windows::core::w!("nightrust-window"), None) }.is_ok();
    Ok(if ours { Kind::Own } else { kind(&id) })
}

/// Recognises a player from the app id Windows gives it.
fn kind(id: &str) -> Kind {
    let id = id.to_lowercase();
    // The installed web app keeps this id in Chrome, Edge and Brave.
    if id.contains("nightrust") {
        Kind::Nightrust
    } else if id.contains("youtube-music") || id.contains("youtubemusic") || id.contains("cinhimbnkkaeohfgghhklpknlkffjgod") {
        Kind::YouTubeMusic
    } else if id.contains("spotify") {
        Kind::Spotify
    } else if ["chrome", "edge", "firefox", "308046b0af4a39cb", "brave", "opera", "vivaldi", "zen", "chromium"]
        .iter()
        .any(|b| id.contains(b))
    {
        Kind::Browser
    } else {
        Kind::Other
    }
}

/// `nightrust --now [seconds]`: prints what is detected, for checking a player.
pub fn report(seconds: u32) {
    let m = start(crate::config::Config::load().follow_others);
    for _ in 0..seconds * 2 {
        std::thread::sleep(Duration::from_millis(500));
        let s = m.state.lock().unwrap().clone();
        let t = s.position + if s.playing { s.at.elapsed().as_secs_f32() } else { 0.0 };
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        let word = s.song.as_ref().and_then(|g| g.words.iter().rev().find(|w| w.start <= t)).map_or("", |w| &w.text);
        let cover = s.cover.as_ref().map_or("none".into(), |c| format!("{}x{}", c.w, c.h));
        let track = s.track.unwrap_or_default();
        println!(
            "{unix:.3} t={t:.2} playing={} cover={cover} {:?} | {} | {} | {:.0} | {word}",
            s.playing, s.status, track.title, track.artist, track.duration
        );
    }
}

enum Change {
    None,
    Duration,
    Track,
}

fn read_cover(thumb: &windows::Storage::Streams::IRandomAccessStreamReference) -> Result<Cover> {
    let stream = thumb.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    decode(&bytes)
}

pub fn decode(bytes: &[u8]) -> Result<Cover> {
    decode_to(bytes, 1000)
}

/// Decodes a picture, scaled down to at most `most` pixels a side.
pub fn decode_to(bytes: &[u8], most: u32) -> Result<Cover> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let k = (most as f32 / w.max(h) as f32).min(1.0);
        let (w, h) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler.cast::<IWICBitmapSource>()?,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Cover { w, h, bgra })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_wait_while_the_sound_is_stuck() {
        let mut s = Stall::default();
        assert_eq!(s.lost(1, true, false, 0.25), 0.0);
        assert_eq!(s.lost(1, true, false, 0.25), 0.0);
        // Stuck: the time before it was noticed counts too, then every moment that passes.
        assert_eq!(s.lost(1, true, true, 0.25), 1.5);
        assert_eq!(s.lost(1, true, true, 0.25), 1.75);
        // Moving again: the lyrics carry on from where the sound is.
        assert_eq!(s.lost(1, true, false, 0.25), 1.75);
        // A fresh position from the player needs no correction.
        assert_eq!(s.lost(2, true, false, 0.25), 0.0);
        // An ordinary pause takes nothing off.
        assert_eq!(s.lost(2, false, true, 0.25), 0.0);
        assert_eq!(s.lost(2, false, true, 0.25), 0.0);
    }

    #[test]
    fn players() {
        assert_eq!(kind("Spotify.exe"), Kind::Spotify);
        assert_eq!(kind("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Kind::Spotify);
        assert_eq!(kind("Chrome"), Kind::Browser);
        assert_eq!(kind("308046B0AF4A39CB"), Kind::Browser);
        assert_eq!(kind("Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod"), Kind::YouTubeMusic);
        assert_eq!(kind("nightrust.exe"), Kind::Nightrust);
        assert_eq!(kind("vlc.exe"), Kind::Other);
    }
}
