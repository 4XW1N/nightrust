//! The full-screen player: what is playing, its lyrics, and where everything goes.
use crate::artwork;
use crate::config::{Config, Palette, Rgb};
use crate::lyrics::{self, Song, Status, Track};
use crate::media::Cover;
use crate::painter::{Align, Fade, Icon, Measure, Painter, Rect, rect};
use crate::styles::{self, View, smooth};
#[path = "browse.rs"]
mod browse;
#[path = "controls.rs"]
mod controls;
#[path = "material.rs"]
mod material;
#[path = "night.rs"]
mod night;
#[path = "sheet.rs"]
mod sheet;
#[path = "shell.rs"]
mod shell;
use crate::media::Command;
use crate::music;
use crate::thumbs::{self, Thumbs};
use browse::Browse;
use controls::Seeking;
use night::Night;
use crate::{package, update};
use crate::look::{Look, Pulse};
use material::Motion;
use shell::{Shell, Side};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const UI: &str = "UI";
const FADE: f32 = 0.7;

/// What the phone lets NightRust see.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Access {
    Denied,
    Nothing,
    /// Spotify's own app plays.
    Spotify,
    /// NightRust plays by itself, from either service.
    Own,
}

/// What a touch asks Android to do. The numbers are used in MainActivity.java.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tap {
    Nothing,
    Previous,
    Toggle,
    Next,
    Seek(f32),
    OpenSpotify,
    OpenYouTubeMusic,
    Allow,
    AppInfo,
    /// The back button found nothing to close.
    Leave,
    /// From the player back to its service.
    Browse,
    /// The back button, for the page.
    PageBack,
    ShowPlayer,
    /// Show the keyboard for the search field.
    Type,
    StartSpotify,
    SignIn,
    /// The screen with the clock, lying on its side.
    Full,
    Unfull,
    /// Android has to allow drawing over other apps.
    Over,
}
impl Tap {
    pub fn code(self) -> [f32; 2] {
        match self {
            Tap::Nothing => [0.0, 0.0],
            Tap::Previous => [1.0, 0.0],
            Tap::Toggle => [2.0, 0.0],
            Tap::Next => [3.0, 0.0],
            Tap::Seek(t) => [4.0, t],
            Tap::OpenSpotify => [5.0, 0.0],
            Tap::OpenYouTubeMusic => [6.0, 0.0],
            Tap::Allow => [7.0, 0.0],
            Tap::AppInfo => [8.0, 0.0],
            Tap::Leave => [9.0, 0.0],
            Tap::Browse => [10.0, 0.0],
            Tap::PageBack => [11.0, 0.0],
            Tap::ShowPlayer => [12.0, 0.0],
            Tap::Type => [13.0, 0.0],
            Tap::StartSpotify => [14.0, 0.0],
            Tap::SignIn => [15.0, 0.0],
            Tap::Full => [16.0, 0.0],
            Tap::Unfull => [17.0, 0.0],
            Tap::Over => [18.0, 0.0],
        }
    }
}

const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

enum News {
    Lyrics(Result<Option<Song>, String>),
    Cover(u32, Cover),
}

struct Art {
    id: i32,
    sharp: Cover,
    soft: Cover,
    palette: Palette,
}

pub struct Player {
    pub p: Painter,
    cfg: Config,
    access: Access,
    pub shell: Shell,
    /// The built-in player; its hidden page is run by Engine.java.
    pub music: music::Player,
    update: update::Shared,
    update_checked: Option<Instant>,
    /// The new version was mentioned.
    update_told: bool,
    thumbs: Thumbs,
    browse: Browse,
    night: Night,
    seeking: Seeking,
    /// A service's sign-in page is shown.
    pub signing: bool,
    track: Track,
    /// Counts songs, so answers for an earlier one are dropped.
    turn: u32,
    /// The picture the music app gave, for recognizing the large one.
    small: Option<Cover>,
    cover_turn: u32,
    song: Option<Song>,
    status: Status,
    retry: Option<Instant>,
    art: Option<Art>,
    old: Option<Art>,
    art_since: Instant,
    arts: i32,
    palette: Palette,
    /// Colours of the chosen design, and its movements.
    look: Look,
    motion: Motion,
    size: (f32, f32),
    /// Moves the edge light with the words, and its time and brightness now.
    pulse: Pulse,
    light: (f32, f32),
    /// Song time and moment of the previous frame.
    sung: (f32, Instant),
    send: Sender<(u32, News)>,
    news: Receiver<(u32, News)>,
}

/// Where things go, for any screen shape.
pub struct Layout {
    pub cover: Rect,
    fade: Fade,
    pub lyrics: Rect,
    title: f32,
    /// Middle and width of the column with the title and buttons.
    cx: f32,
    u: f32,
    pub bar: Rect,
    pub previous: Rect,
    pub toggle: Rect,
    pub next: Rect,
    /// Outside the other two; 10 seconds back and forwards for Spotify's app.
    pub shuffle: Rect,
    pub repeat: Rect,
    pub style: Rect,
    pub source: Rect,
    /// Opens the screen with the clock.
    pub full: Rect,
}

pub fn layout(w: f32, h: f32) -> Layout {
    let tall = h >= w;
    let (x0, pw) = if tall { (0.0, w) } else { (h, w - h) };
    // A nearly square screen has no room beside the cover.
    let (x0, pw) = if pw < w * 0.4 { (w * 0.5, w * 0.5) } else { (x0, pw) };
    let u = pw.min(h * 0.9);
    let cx = x0 + pw / 2.0;
    // Stacked upwards from the buttons, so nothing meets on wide screens.
    let row = h * 0.885;
    let bar = row - u * 0.16;
    let title = bar - u * 0.15;
    let top = if tall { h * 0.36 } else { h * 0.06 };
    let round = |x: f32, r: f32| rect(x - r, row - r, 2.0 * r, 2.0 * r);
    // Level with "Full screen", beside the cover's top corner.
    let chip = |x: f32| rect(x, h * 0.055, u * 0.23, u * 0.08);
    let cover_h = (w * 1.1).min(h * 0.52);
    Layout {
        cover: if tall { rect(0.0, 0.0, w, cover_h) } else { rect(0.0, 0.0, h.min(w * 0.6), h) },
        fade: if tall { Fade::Down } else { Fade::Right },
        lyrics: rect(x0, top, pw, title - u * 0.02 - top),
        title,
        cx,
        u,
        bar: rect(cx - u * 0.42, bar, u * 0.84, u * 0.008),
        previous: round(cx - u * 0.19, u * 0.06),
        toggle: round(cx, u * 0.082),
        next: round(cx + u * 0.19, u * 0.06),
        shuffle: round(cx - u * 0.36, u * 0.05),
        repeat: round(cx + u * 0.36, u * 0.05),
        style: chip(u * 0.05),
        source: chip(u * 0.31),
        full: rect(w - u * 0.05 - u * 0.25, h * 0.055, u * 0.25, u * 0.08),
    }
}

/// The sung parts of a song, short pauses included.
fn sung(lines: &[lyrics::Line]) -> Vec<(f32, f32)> {
    let mut parts: Vec<(f32, f32)> = Vec::new();
    for l in lines {
        match parts.last_mut() {
            Some(p) if l.start - p.1 < 5.0 => p.1 = p.1.max(l.end),
            _ => parts.push((l.start, l.end)),
        }
    }
    parts
}

/// The largest difference between two sets of colours.
fn far(a: Palette, b: Palette) -> f32 {
    let d = |a: Rgb, b: Rgb| (a.0 - b.0).abs().max((a.1 - b.1).abs()).max((a.2 - b.2).abs());
    d(a.lyric, b.lyric).max(d(a.accent, b.accent)).max(d(a.glow_a, b.glow_a)).max(d(a.glow_b, b.glow_b))
}

fn clock(t: f32) -> String {
    let t = t.max(0.0) as u32;
    format!("{}:{:02}", t / 60, t % 60)
}

impl Player {
    pub fn new(measure: Measure) -> Player {
        let (send, news) = channel();
        let cfg = Config::load();
        let mut music = music::Player::new(1.0);
        (music.shuffle, music.repeat, music.minutes) = (cfg.shuffle, cfg.repeat, cfg.sleep_minutes);
        Player {
            p: Painter::new(measure),
            palette: cfg.palette(),
            look: Look::glass(cfg.palette()),
            motion: Motion::new(),
            cfg,
            access: Access::Nothing,
            shell: Shell::new(),
            music,
            update: std::sync::Arc::new(std::sync::Mutex::new(update::State::Unknown)),
            update_checked: None,
            update_told: false,
            thumbs: Thumbs::new(),
            browse: Browse::new(),
            night: Night::new(),
            seeking: Seeking::default(),
            signing: false,
            track: Track::default(),
            turn: 0,
            small: None,
            cover_turn: 0,
            song: None,
            status: Status::Idle,
            retry: None,
            art: None,
            old: None,
            art_since: Instant::now(),
            arts: 0,
            size: (1.0, 1.0),
            pulse: Pulse::default(),
            light: (0.0, 0.5),
            sung: (0.0, Instant::now()),
            send,
            news,
        }
    }

    pub fn set_access(&mut self, a: Access) {
        self.access = a;
        match a {
            Access::Spotify => {
                self.shell.stay(Side::Spotify);
                self.shell.app = true;
            }
            Access::Own => {
                self.shell.stay(Side::of(self.music.service));
                self.shell.app = false;
            }
            _ => self.night.on = false,
        }
    }
    /// No song is shown.
    fn starting(&self) -> bool {
        matches!(self.access, Access::Denied | Access::Nothing)
    }

    /// The music app reports its song, often several times as details arrive.
    pub fn set_track(&mut self, t: Track, cover: Option<Cover>) {
        let first_cover = cover.is_some() && self.small.is_none();
        let same = t.title == self.track.title && t.artist == self.track.artist;
        // The length is sometimes only known a moment later, and it matters for finding lyrics.
        let better = same && (t.duration - self.track.duration).abs() > 1.5 && t.duration > 1.0;
        if !same || better {
            self.turn += 1;
            self.track = t;
            if !same {
                self.forget_seeking();
            }
            if !same || cover.is_some() {
                self.small = cover.clone();
            }
            self.song = None;
            self.retry = None;
            self.status = Status::Idle;
            if !self.track.title.is_empty() {
                self.search();
            }
            if !same && cover.is_none() {
                self.show(None);
            }
        } else if first_cover {
            // Several covers can fit a song; now the right one can be recognized.
            self.small = cover.clone();
            self.look_up_cover();
        }
        if let Some(c) = cover {
            // A large cover may already have been found.
            let larger = |a: &Art| c.w.min(c.h) > a.sharp.w.min(a.sharp.h);
            if !same || self.art.as_ref().is_none_or(larger) {
                self.show(Some(c));
            }
        }
    }

    fn search(&mut self) {
        self.status = Status::Searching;
        self.look_up_lyrics();
        self.look_up_cover();
    }

    fn look_up_cover(&mut self) {
        self.cover_turn += 1;
        let (turn, track, send) = (self.turn, self.track.clone(), self.send.clone());
        let (asked, cover) = (self.cover_turn, self.small.clone());
        std::thread::spawn(move || {
            if let Ok(Some(c)) = artwork::fetch(&track, cover.as_ref()) {
                let _ = send.send((turn, News::Cover(asked, c)));
            }
        });
    }

    fn look_up_lyrics(&self) {
        let (turn, track, send) = (self.turn, self.track.clone(), self.send.clone());
        std::thread::spawn(move || {
            let _ = send.send((turn, News::Lyrics(lyrics::fetch(&track))));
        });
    }

    fn show(&mut self, cover: Option<Cover>) {
        self.arts += 1;
        let id = self.arts;
        let new = cover.map(|c| Art { id, soft: c.soft(), palette: Palette::from_cover(&c.bgra), sharp: c });
        self.old = std::mem::replace(&mut self.art, new);
        self.art_since = Instant::now();
    }

    fn catch_up(&mut self) {
        while let Ok((turn, news)) = self.news.try_recv() {
            if turn != self.turn {
                continue;
            }
            match news {
                News::Cover(asked, c) if asked == self.cover_turn => self.show(Some(c)),
                News::Cover(..) => {}
                News::Lyrics(Ok(Some(s))) => {
                    self.status = Status::Found { word_sync: s.word_sync, loose: s.loose };
                    self.song = Some(s);
                }
                News::Lyrics(Ok(None)) => self.status = Status::Missing,
                News::Lyrics(Err(_)) => {
                    self.status = Status::Offline;
                    self.retry = Some(Instant::now() + Duration::from_secs(8));
                }
            }
        }
        if self.retry.is_some_and(|r| Instant::now() >= r) {
            self.retry = None;
            self.look_up_lyrics();
        }
    }

    /// Pixels of a picture named in the drawing, with its width.
    pub fn pixels(&self, id: i32) -> Option<(u32, Vec<i32>)> {
        if id / 2 >= thumbs::FIRST {
            return self.thumbs.by_id(id / 2).map(|c| (c.w, c.argb()));
        }
        let a = [&self.art, &self.old].into_iter().flatten().find(|a| a.id == id / 2)?;
        let c = if id % 2 == 1 { &a.soft } else { &a.sharp };
        Some((c.w, c.argb()))
    }

    /// Records a frame at song time `t`. Returns whether the next one will differ.
    /// The sound itself can't be measured here without the right to use the microphone, so the edge
    /// light follows the singing: a beat with every word, a stronger one with every line.
    fn follow_words(&mut self, t: f32, playing: bool) {
        let (before, at) = std::mem::replace(&mut self.sung, (t, Instant::now()));
        let mut beat = 0.0;
        // Larger steps are jumps in the song.
        if playing && self.cfg.pulse && t > before && t - before < 0.5
            && let Some(song) = &self.song
        {
            let now = |start: f32| start > before && start <= t;
            if song.lines.iter().any(|l| now(l.start)) {
                beat = 1.0;
            } else if song.words.iter().any(|w| now(w.start)) {
                beat = 0.6;
            }
        }
        self.light = self.pulse.step(at.elapsed().as_secs_f32(), None, beat);
    }

    /// See `Native.update`.
    pub fn step_update(&mut self) -> String {
        if self.cfg.check_updates && self.update_checked.is_none_or(|t| t.elapsed() > DAY) {
            self.update_checked = Some(Instant::now());
            update::check(&self.update);
        }
        if let Some(path) = package::take() {
            return path;
        }
        match &*self.update.lock().unwrap() {
            update::State::Available(r) if !std::mem::replace(&mut self.update_told, true) => {
                format!("NightRust {} is ready, see the settings", r.version)
            }
            _ => String::new(),
        }
    }
    pub fn update_refused(&mut self, why: String) {
        let none = why.is_empty();
        *self.update.lock().unwrap() = if none { update::State::Unknown } else { update::State::Failed(why) };
        if none {
            // Offers it again.
            update::check(&self.update);
        }
    }

    pub fn over_stay(&self) -> f32 {
        self.cfg.over_stay
    }
    pub fn over_apps(&self) -> bool {
        self.cfg.over_apps
    }

    /// The edge light and lyrics alone, to lie over other apps. `own` is for the built-in player's
    /// song; `t` and `playing` tell about Spotify's app.
    pub fn over(&mut self, w: f32, h: f32, t: f32, playing: bool, own: bool) -> bool {
        self.thumbs.arrive();
        if own {
            self.take_song();
        }
        self.catch_up();
        let (t, playing) = if own { (self.music.position(), self.music.playing) } else { (t, playing) };
        let t = t + self.cfg.offset;
        self.follow_words(t, playing);
        self.p.begin();
        if !self.cfg.over_apps {
            return false;
        }
        let want = self.art.as_ref().filter(|_| self.cfg.match_album).map_or(self.cfg.palette(), |a| a.palette);
        self.palette = self.palette.mix(want, 0.08);
        if self.cfg.over_lyrics && let Some(song) = &self.song {
            let size = w.min(h) * 0.075 * self.cfg.size;
            let v = View {
                cx: w / 2.0,
                cy: h * self.cfg.position,
                w: w.min(h * 1.2) * 0.88,
                h: size * 7.0,
                size,
                alpha: 1.0,
                icons: self.cfg.icons,
                shadow: true,
            };
            styles::draw(self.cfg.style, &mut self.p, song, t, v, self.palette);
        }
        if self.cfg.show_glow {
            // Touches on the app itself still go by its own size.
            let size = std::mem::replace(&mut self.size, (w, h));
            self.edge_light();
            self.size = size;
        }
        true
    }

    pub fn frame(&mut self, w: f32, h: f32, t: f32, playing: bool) -> bool {
        self.thumbs.arrive();
        self.follow_music();
        self.catch_up();
        let (t, playing) = if self.access == Access::Own { (self.music.position(), self.music.playing) } else { (t, playing) };
        self.follow_words(t + self.cfg.offset, playing);
        self.size = (w, h);
        self.p.begin();
        let l = layout(w, h);
        let own = self.cfg.palette();
        let want = self.art.as_ref().filter(|_| self.cfg.match_album).map_or(own, |a| a.palette);
        self.palette = self.palette.mix(want, 0.08);
        let mut moving = self.step_look(playing || self.music.playing);
        moving |= self.look.you && far(self.palette, want) > 0.004;
        if self.starting() || self.night.on {
            moving |= if self.starting() { self.draw_shell(w, h) } else { self.draw_night(t, playing) };
            self.ripple();
            return moving;
        }
        moving |= self.step_seeking(t);
        let you = self.look.you;
        let black = if you { self.look.bg } else { Rgb::BLACK };
        // In Material the player grows out of the small one.
        let window = self.window();
        if let Some((r, radius, k)) = window {
            self.p.fill(rect(0.0, 0.0, w, h), 0.0, black, 1.0);
            self.p.clip_round(r, radius * (1.0 - k));
        }
        self.p.fill(rect(0.0, 0.0, w, h), 0.0, black, 1.0);

        let k = smooth(self.art_since.elapsed().as_secs_f32() / FADE);
        if k >= 1.0 {
            self.old = None;
        }
        let old = self.old.as_ref().map(|a| (a.id, 1.0));
        let new = self.art.as_ref().map(|a| (a.id, k));
        for (id, a) in old.into_iter().chain(new) {
            self.p.cover(id, true, rect(0.0, 0.0, w, h), Fade::No, a);
        }
        self.p.fill(rect(0.0, 0.0, w, h), 0.0, black, if you { 0.72 } else { 0.5 });
        let leaving = old.map(|(id, _)| (id, 1.0 - if new.is_some() { 0.0 } else { k }));
        for (id, a) in leaving.into_iter().chain(new) {
            self.p.cover(id, false, l.cover, l.fade, a);
        }
        self.p.gradient(rect(0.0, h * 0.55, w, h * 0.45), (black, 0.0), (black, 0.75));
        // Before the lyrics, which would only make the glass restless.
        self.behind();
        self.playing(&l, t, playing);
        if playing && self.cfg.show_glow {
            self.edge_light();
        }
        if window.is_some() {
            self.p.unclip();
        }
        self.ripple();
        moving || window.is_some() || playing || k < 1.0 || self.status == Status::Searching
    }

    fn centred(&mut self, l: &Layout, s: &str, y: f32, size: f32, weight: i32, a: f32) {
        // Long titles are drawn smaller, then cut.
        let width = self.p.text_width(s, UI, size, weight).max(1.0);
        let k = (l.u * 0.88 / width).min(1.0);
        let mut s = s.to_string();
        let size = size * k.max(0.62);
        if k < 0.62 {
            while s.chars().count() > 1 && self.p.text_width(&format!("{s}…"), UI, size, weight) > l.u * 0.88 {
                s.pop();
            }
            s = format!("{}…", s.trim_end());
        }
        self.p.text(&s, UI, l.cx, y, size, weight, Align::Center, self.look.text, a);
    }

    fn button(&mut self, r: Rect, label: &str, primary: bool) {
        let k = self.look;
        let front = if primary { k.on_main } else if k.you { k.on_pick } else { self.look.text };
        let round = self.corner(r);
        if primary || k.you {
            self.p.fill(r, round, if primary { k.main } else { k.pick }, 1.0);
        } else {
            self.edged(r, r.h / 2.0, self.look.line, self.look.bg, 1.0);
        }
        let size = r.h * 0.34;
        let y = r.y + r.h / 2.0 - size * crate::painter::LINE_H / 2.0;
        self.p.text(label, UI, r.x + r.w / 2.0, y, size, 500, Align::Center, front, 1.0);
    }

    /// A shape with a hairline around it.
    fn edged(&mut self, r: Rect, radius: f32, line: Rgb, inside: Rgb, a: f32) {
        let d = (r.h * 0.025).max(1.0);
        self.p.fill(r, radius, line, a);
        self.p.fill(rect(r.x + d, r.y + d, r.w - 2.0 * d, r.h - 2.0 * d), (radius - d).max(0.0), inside, a);
    }

    /// Why there are no lyrics to show.
    fn no_lyrics(&self) -> Option<&'static str> {
        match self.status {
            Status::Searching => Some("Looking for lyrics…"),
            Status::Missing => Some("No timed lyrics for this song"),
            Status::Offline => Some("No internet, trying again soon"),
            _ => None,
        }
    }

    fn playing(&mut self, l: &Layout, t: f32, playing: bool) {
        let a = l.lyrics;
        match &self.song {
            Some(song) => {
                let v = View {
                    cx: a.x + a.w / 2.0,
                    cy: a.y + a.h * 0.5,
                    w: a.w * 0.96,
                    h: a.h,
                    size: l.u * 0.115 * self.cfg.size,
                    alpha: 1.0,
                    icons: self.cfg.icons,
                    shadow: true,
                };
                self.p.clip(a);
                styles::draw(self.cfg.style, &mut self.p, song, t + self.cfg.offset, v, self.palette);
                self.p.unclip();
            }
            None => {
                let s = self.no_lyrics().unwrap_or("");
                self.centred(l, s, a.y + a.h * 0.6, l.u * 0.042, 500, 0.7);
            }
        }
        self.hint(l);
        let (title, artist) = (self.track.title.clone(), self.track.artist.clone());
        self.centred(l, &title, l.title, l.u * 0.058, 600, 1.0);
        self.centred(l, &artist, l.title + l.u * 0.08, l.u * 0.038, 500, 0.72);

        // A finger on the bar shows its own place there.
        let t = self.bar_time();
        if self.look.you {
            return self.controls(l, t, playing);
        }
        let b = l.bar;
        let long = self.track.duration;
        let at = if long > 1.0 { (t / long).clamp(0.0, 1.0) } else { 0.0 };
        // As on the PC, the bar shows where the song is sung; the rest of it is quieter.
        let accent = self.palette.lyric;
        let parts = if long > 1.0 { self.song.as_ref().map(|s| sung(&s.lines)).unwrap_or_default() } else { Vec::new() };
        let (r, off) = (b.h / 2.0, self.cfg.offset);
        let to = |t: f32| b.x + b.w * ((t - off) / long.max(1.0)).clamp(0.0, 1.0);
        let done = b.x + b.w * at;
        self.p.fill(b, r, self.look.text, 0.16);
        for &(from, end) in &parts {
            self.p.fill(rect(to(from), b.y, to(end) - to(from), b.h), r, self.look.text, 0.2);
        }
        self.p.fill(rect(b.x, b.y, (done - b.x).max(b.h), b.h), r, accent, if parts.is_empty() { 1.0 } else { 0.5 });
        for &(from, end) in &parts {
            if to(from) < done {
                self.p.fill(rect(to(from), b.y, to(end).min(done) - to(from), b.h), r, accent, 1.0);
            }
        }
        let lift = self.seeking.lift;
        let (kw, kh) = (l.u * (0.056 + 0.022 * lift), l.u * (0.036 + 0.016 * lift));
        let x = b.x + kw / 2.0 + (b.w - kw) * at;
        self.knob(rect(x - kw / 2.0, b.y + r - kh / 2.0, kw, kh), lift, accent, self.look.text.mix(self.look.bg, 0.65), b.x + b.w);
        let (y, s) = (b.y + b.h * 2.6, l.u * 0.029);
        self.p.text(&clock(t.min(long.max(0.0))), UI, b.x, y, s, 500, Align::Left, self.look.muted, 1.0);
        self.p.text(&clock(long), UI, b.x + b.w, y, s, 500, Align::Right, self.look.muted, 1.0);

        for (r, icon, main) in [
            (l.previous, Icon::Previous, false),
            (l.toggle, if playing { Icon::Pause } else { Icon::Play }, true),
            (l.next, Icon::Next, false),
        ] {
            let (x, y, half) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0);
            if main {
                self.p.circle(x, y, half, self.look.text, 1.0);
            }
            self.p.icon(icon, x, y, half * if main { 0.4 } else { 0.48 }, if main { self.look.on_main } else { self.look.text }, 1.0);
        }
        self.outer_buttons(l);
        let source = if self.access == Access::Spotify { "Spotify" } else { self.music.service.name() };
        for (r, label) in [(l.style, self.cfg.style.name()), (l.source, source), (l.full, "Full screen")] {
            // Dark enough for white covers.
            if self.look.flat {
                self.p.fill(r, r.h / 2.0, self.look.bg, 0.72);
            } else {
                self.p.glass(r, r.h / 2.0, self.look.bg, 0.5, 1.0);
            }
            let s = l.u * 0.028;
            self.p.text(label, UI, r.x + r.w / 2.0, r.y + r.h / 2.0 - s * crate::painter::LINE_H / 2.0, s, 500, Align::Center, self.look.text, 1.0);
        }
    }

    pub fn tap(&mut self, x: f32, y: f32) -> Tap {
        let mut l = layout(self.size.0, self.size.1);
        if self.look.you {
            [l.previous, l.toggle, l.next] = material::transport(&l);
        }
        if self.starting() {
            return self.tap_shell(x, y);
        }
        if self.night.on {
            return self.tap_night(x, y);
        }
        if l.full.has(x, y) {
            self.set_night(true);
            return Tap::Full;
        }
        let tap = match self.access {
            _ if l.previous.has(x, y) => Tap::Previous,
            _ if l.toggle.has(x, y) => Tap::Toggle,
            _ if l.next.has(x, y) => Tap::Next,
            _ if l.shuffle.has(x, y) => return self.tap_outer(false),
            _ if l.repeat.has(x, y) => return self.tap_outer(true),
            _ if l.style.has(x, y) => {
                self.next_style();
                Tap::Nothing
            }
            // On the cover these lie over the lyrics, so they come first.
            Access::Spotify if l.source.has(x, y) => Tap::OpenSpotify,
            Access::Own if l.source.has(x, y) => Tap::Browse,
            _ if l.lyrics.has(x, y) => return self.tap_lyrics(l.lyrics, x),
            _ if self.on_bar(&l, x, y) => return self.go(self.bar_place(&l, x)),
            _ => Tap::Nothing,
        };
        self.transport(tap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Style;

    pub const SCREENS: [(f32, f32); 7] =
        [(1080.0, 2400.0), (2400.0, 1080.0), (720.0, 1280.0), (1280.0, 720.0), (1600.0, 2560.0), (2560.0, 1600.0), (2000.0, 1800.0)];

    pub fn player() -> Player {
        let mut p = Player::new(Box::new(|s, _| {
            let mut v = vec![s.chars().count() as f32 * 0.55];
            s.chars().enumerate().for_each(|(i, c)| v.extend([c.len_utf16() as f32, i as f32 * 0.55]));
            v
        }));
        // Not what another test has just saved.
        p.cfg = Config::default();
        (p.music.shuffle, p.music.repeat, p.music.minutes) = (p.cfg.shuffle, p.cfg.repeat, p.cfg.sleep_minutes);
        p.access = Access::Spotify;
        p.track = Track { title: "Song".into(), artist: "Someone".into(), duration: 200.0, ..Default::default() };
        p
    }

    #[test]
    fn everything_fits_on_every_screen() {
        for (w, h) in SCREENS {
            let l = layout(w, h);
            let row = [l.shuffle, l.previous, l.toggle, l.next, l.repeat];
            let top = [l.style, l.source, l.full];
            for r in row.iter().chain(&top).chain([&l.bar, &l.lyrics]) {
                assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= w + 0.5 && r.y + r.h <= h, "{r:?} on {w}x{h}");
            }
            for r in [&row[..], &top] {
                assert!(r.windows(2).all(|p| p[0].x + p[0].w <= p[1].x + 1.0), "buttons overlap on {w}x{h}");
            }
            assert!(h < w || l.style.y + l.style.h <= l.lyrics.y, "the lyrics hide a button on {w}x{h}");
            assert!(l.lyrics.y + l.lyrics.h <= l.title);
            assert!(l.title + l.u * 0.08 + l.u * 0.052 <= l.bar.y, "title meets the bar on {w}x{h}");
            assert!(l.bar.y + l.u * 0.062 <= l.toggle.y, "times meet the buttons on {w}x{h}");
        }
    }

    #[test]
    fn touches_reach_the_right_button() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.size = (w, h);
            let l = layout(w, h);
            let mid = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
            for (r, want) in [(l.previous, Tap::Previous), (l.toggle, Tap::Toggle), (l.next, Tap::Next), (l.source, Tap::OpenSpotify)] {
                let (x, y) = mid(r);
                assert_eq!(p.tap(x, y), want);
            }
            let (x, y) = mid(l.bar);
            assert!(matches!(p.tap(x, y), Tap::Seek(t) if (t - 100.0).abs() < 0.5));
        }
    }

    #[test]
    fn every_style_draws_in_both_directions() {
        for (w, h) in SCREENS {
            for style in Style::ALL {
                let mut p = player();
                p.song = Some(Song::demo());
                p.cfg.style = style;
                p.frame(w, h, 4.5, true);
                let glyphs = p.p.texts.len();
                assert!(glyphs > 8 && p.p.out.len() > 100, "{style:?}: {glyphs} texts");
            }
        }
    }

    #[test]
    fn answers_for_an_earlier_song_are_dropped() {
        let mut p = player();
        p.turn = 2;
        p.send.send((1, News::Lyrics(Ok(Some(Song::demo()))))).unwrap();
        p.catch_up();
        assert!(p.song.is_none());
        p.send.send((2, News::Lyrics(Ok(Some(Song::demo()))))).unwrap();
        p.catch_up();
        assert!(p.song.is_some());
    }

    #[test]
    fn a_late_small_cover_replaces_the_first_search() {
        let mut p = player();
        let card = |n: u32| Cover { w: n, h: n, bgra: vec![90; (n * n * 4) as usize] };
        // Titles without letters are answered without the network.
        let t = Track { title: "!".into(), artist: "!".into(), album: String::new(), duration: 100.0 };
        p.set_track(t.clone(), None);
        let first = p.cover_turn;
        p.set_track(t.clone(), Some(card(8)));
        assert_eq!(p.cover_turn, first + 1);
        p.send.send((p.turn, News::Cover(first, card(64)))).unwrap();
        p.catch_up();
        assert_eq!(p.art.as_ref().unwrap().sharp.w, 8);
        p.send.send((p.turn, News::Cover(first + 1, card(32)))).unwrap();
        p.catch_up();
        assert_eq!(p.art.as_ref().unwrap().sharp.w, 32);
        p.set_track(t, Some(card(8)));
        assert_eq!(p.cover_turn, first + 1);
    }

    #[test]
    fn connected_scripts_stay_whole() {
        assert!(styles::joined("\u{627}\u{644}\u{62d}\u{628}") && styles::joined("\u{926}\u{93f}\u{932}"));
        assert!(!styles::joined("don't") && !styles::joined("\u{4f60}\u{597d}"));
    }
}
