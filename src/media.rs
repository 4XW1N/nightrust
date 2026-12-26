//! Watches whatever Windows says is playing (Spotify, Apple Music, browsers, ...).
use crate::artwork;
use crate::config::{Palette, Source};
use crate::lyrics::{self, Song, Status, Track};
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
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Toggle,
    Next,
    Previous,
}

pub struct Media {
    pub state: Arc<Mutex<State>>,
    pub commands: mpsc::Sender<Command>,
    pub source: Arc<Mutex<Source>>,
}

pub fn start(source: Source) -> Media {
    let source = Arc::new(Mutex::new(source));
    let state = Arc::new(Mutex::new(State {
        track: None,
        playing: false,
        position: 0.0,
        at: Instant::now(),
        song: None,
        status: Status::Idle,
        cover: None,
        palette: None,
    }));
    let (tx, rx) = mpsc::channel();
    let shared = state.clone();
    let wanted = source.clone();
    std::thread::spawn(move || {
        com_init();
        let mut watcher = Watcher { shared, wanted, manager: None, played: 0.0, last: Instant::now(), cover_tries: 0 };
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
    Media { state, commands: tx, source }
}

/// Every thread that decodes pictures or talks to the media service needs this first.
pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

struct Watcher {
    shared: Arc<Mutex<State>>,
    wanted: Arc<Mutex<Source>>,
    manager: Option<Manager>,
    /// Time spent playing this track, for players that report no position.
    played: f32,
    last: Instant,
    cover_tries: u32,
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
    }

    /// The session to follow: playing beats paused, then music apps beat browser tabs, and tabs that
    /// name an album beat plain videos. Ties go to the one Windows calls current.
    fn session(&mut self) -> Result<Option<Session>> {
        if self.manager.is_none() {
            self.manager = Some(Manager::RequestAsync()?.join()?);
        }
        let m = self.manager.as_ref().unwrap();
        let wanted = *self.wanted.lock().unwrap();
        let mut all: Vec<Session> = m.GetCurrentSession().into_iter().chain(m.GetSessions()?).collect();
        all.retain(|s| {
            let kind = session_kind(s);
            match wanted {
                Source::Any => true,
                Source::Spotify => kind == Ok(Kind::Spotify),
                Source::YouTubeMusic => matches!(kind, Ok(Kind::Browser | Kind::YouTubeMusic)),
            }
        });
        let rank = |s: &Session| {
            let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|p| p == Playback::Playing);
            let music = match session_kind(s) {
                Ok(Kind::Browser) => {
                    let album = s.TryGetMediaPropertiesAsync().and_then(|p| p.join()).and_then(|p| p.AlbumTitle());
                    album.is_ok_and(|a| !a.is_empty()) as u8
                }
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
        let Some(session) = self.session()? else {
            self.clear();
            return Ok(());
        };
        if let Some(c) = command {
            let _ = match c {
                Command::Toggle => session.TryTogglePlayPauseAsync(),
                Command::Next => session.TrySkipNextAsync(),
                Command::Previous => session.TrySkipPreviousAsync(),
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
        let changed = {
            let s = self.shared.lock().unwrap();
            // The duration often arrives a moment after the title, so it alone must not restart the
            // position clock, but it does deserve a better-informed lyrics search.
            match &s.track {
                Some(t) if t.title == track.title && t.artist == track.artist => {
                    if (t.duration - track.duration).abs() > 1.0 { Change::Duration } else { Change::None }
                }
                _ => Change::Track,
            }
        };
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
                let age = secs(clock - line.LastUpdatedTime()?.UniversalTime);
                if (0.0..duration).contains(&age) {
                    p += age * rate;
                }
            }
            p.min(duration)
        } else {
            // No timeline at all: assume the song started when it first showed up.
            if playing {
                self.played += now.duration_since(self.last).as_secs_f32();
            }
            self.played
        };
        self.last = now;

        {
            let mut s = self.shared.lock().unwrap();
            s.playing = playing;
            s.position = position;
            s.at = now;
            if !matches!(changed, Change::None) {
                s.track = Some(track.clone());
                s.song = None;
                s.status = Status::Searching;
                if matches!(changed, Change::Track) {
                    s.cover = None;
                    s.palette = None;
                }
            }
        }
        if !matches!(changed, Change::None) {
            self.search(track);
        }

        // Cover art also tends to lag behind the title.
        let missing = self.shared.lock().unwrap().cover.is_none();
        if missing && self.cover_tries < 20 {
            self.cover_tries += 1;
            if let Ok(cover) = props.Thumbnail().and_then(|t| read_cover(&t)) {
                let palette = Palette::from_cover(&cover.bgra);
                let cover = Arc::new(cover);
                {
                    let mut s = self.shared.lock().unwrap();
                    s.palette = palette;
                    s.cover = Some(cover.clone());
                }
                self.sharpen(Some(cover));
            } else if self.cover_tries == 20 {
                self.sharpen(None);
            }
        }
        Ok(())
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
                            s.palette = Palette::from_cover(&big.bgra);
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
    Spotify,
    YouTubeMusic,
    Browser,
    Other,
}

/// Windows names every app built on WebView2 "msedgewebview2.exe", our own YouTube Music window
/// included, so that name only counts as music while the window is open.
fn session_kind(s: &Session) -> Result<Kind> {
    let id = s.SourceAppUserModelId()?.to_string();
    let ours = id.eq_ignore_ascii_case("msedgewebview2.exe")
        && unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(windows::core::w!("nightrust-music"), None) }.is_ok();
    Ok(if ours { Kind::YouTubeMusic } else { kind(&id) })
}

/// Recognises a player from the app id Windows gives it.
fn kind(id: &str) -> Kind {
    let id = id.to_lowercase();
    // The installed web app keeps this id in Chrome, Edge and Brave.
    if id.contains("youtube-music") || id.contains("youtubemusic") || id.contains("cinhimbnkkaeohfgghhklpknlkffjgod") {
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
    let m = start(crate::config::Config::load().source);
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
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let k = (1600.0 / w.max(h) as f32).min(1.0);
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
    fn players() {
        assert_eq!(kind("Spotify.exe"), Kind::Spotify);
        assert_eq!(kind("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Kind::Spotify);
        assert_eq!(kind("Chrome"), Kind::Browser);
        assert_eq!(kind("308046B0AF4A39CB"), Kind::Browser);
        assert_eq!(kind("Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod"), Kind::YouTubeMusic);
        assert_eq!(kind("vlc.exe"), Kind::Other);
    }
}
