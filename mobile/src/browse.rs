//! The music library drawn by NightRust: search, home, libraries, the queue and a small player.
//! The songs come from music.rs, whose hidden page also makes the sound.
use super::material::Aim;
use super::shell::{Room, Side};
use super::{Access, Player, Tap, UI};
use crate::drop::Drop;
use crate::config::Rgb;
use crate::menu::{Act, Menu};
use crate::music::{Item, Kind, Load};
use crate::painter::{Align, Icon, Rect, rect};
use crate::thumbs::SMALL;
use std::collections::HashMap;
use std::time::Instant;

/// Songs of a shelf shown before "Show all".
const FEW: usize = 5;
/// How quickly a flick comes to rest, and the speed at which it has.
const DRAG: f32 = 2.6;
const REST: f32 = 24.0;

#[derive(Clone, PartialEq, Debug)]
enum What {
    Heading(usize, bool),
    Song(usize, usize),
    /// Lists side by side, moved sideways.
    Strip(usize),
    Queued(usize),
    /// "Play" and "Shuffle" for all songs of this shelf.
    All(usize),
    Say(String),
    Retry,
    SignIn,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Home,
    Library,
    Queue,
    App,
    SignIn,
    Back,
}

struct Hold {
    x: f32,
    y: f32,
    strip: Option<usize>,
    /// Decided by the first movement: sideways or not.
    sideways: Option<bool>,
}

pub struct Browse {
    /// How far each strip of the current page is moved.
    across: HashMap<usize, f32>,
    hold: Option<Hold>,
    speed: f32,
    strip: Option<usize>,
    last: Instant,
    pub(super) drop: Drop,
    /// The menu of a song, while it is open, and where a finger on it was last.
    pub(super) menu: Option<Menu>,
    menu_hold: Option<f32>,
    /// Texts cut to fit, by text, size and room.
    cut: HashMap<(String, u32, u32), String>,
}
impl Browse {
    pub fn new() -> Browse {
        Browse { across: HashMap::new(), hold: None, speed: 0.0, strip: None, last: Instant::now(), drop: Drop::default(), menu: None, menu_hold: None, cut: HashMap::new() }
    }
    pub fn rest(&mut self) {
        self.across.clear();
        (self.hold, self.speed) = (None, 0.0);
    }
}

pub struct Parts {
    pub u: f32,
    pub field: Rect,
    tabs: Rect,
    list: Rect,
    note: Option<Rect>,
    pub mini: Option<Rect>,
}

/// The glass inside a full-width strip `q`.
fn floating(q: Rect, u: f32) -> Rect {
    rect(u * 0.03, q.y + u * 0.004, q.w - u * 0.06, q.h - u * 0.008)
}

/// The two buttons above a list's songs.
fn pair(q: Rect, u: f32) -> [Rect; 2] {
    [0.05, 0.37].map(|x| rect(u * x, q.y + u * 0.015, u * 0.3, u * 0.105))
}

/// A square `r` to each side of the middle of `q`.
fn around(q: Rect, r: f32) -> Rect {
    rect(q.x + q.w / 2.0 - r, q.y + q.h / 2.0 - r, 2.0 * r, 2.0 * r)
}

fn card(u: f32) -> (f32, f32) {
    (u * 0.34, u * 0.47)
}

impl Player {
    pub(super) fn parts(&self, r: &Room) -> Parts {
        let (u, p, pad) = (r.u, r.page, r.u * 0.05);
        let field = rect(pad, p.y + u * 0.01, p.w - 2.0 * pad, u * 0.105);
        let tabs = rect(0.0, field.y + field.h + u * 0.015, p.w, u * 0.11);
        let mut low = p.y + p.h;
        let mini = (self.music.song().is_some() && !self.outside()).then(|| {
            low -= u * 0.15;
            rect(0.0, low, p.w, u * 0.15)
        });
        let note = (!self.music.note.is_empty() && !self.outside()).then(|| {
            low -= u * 0.08;
            rect(0.0, low, p.w, u * 0.08)
        });
        let top = tabs.y + tabs.h;
        Parts { u, field, tabs, list: rect(0.0, top, p.w, low - top), note, mini }
    }

    pub fn field(&self) -> Rect {
        self.parts(&self.room()).field
    }

    /// Spotify's own app is shown instead of the library.
    pub fn outside(&self) -> bool {
        self.shell.side == Some(Side::Spotify) && (self.shell.app || self.music.service != Side::Spotify.service())
    }

    fn browsing(&self) -> bool {
        let s = &self.shell;
        self.starting() && s.side.is_some() && s.grown() && !s.settings && !self.signing && !self.outside()
    }

    fn tabs(&mut self, p: &Parts) -> Vec<(Rect, Tab, &'static str)> {
        let u = p.u;
        if self.outside() && !self.cfg.spotify_here {
            return Vec::new();
        }
        if !self.outside() && matches!(self.music.page().kind, Kind::List(_) | Kind::Artist(_) | Kind::Shelf | Kind::Search(_)) {
            return vec![(rect(0.0, p.tabs.y, p.tabs.w * 0.8, p.tabs.h), Tab::Back, "")];
        }
        let mut names = vec![(Tab::Home, "Home"), (Tab::Library, "Libraries")];
        if !self.music.queue.is_empty() {
            names.push((Tab::Queue, "Queue"));
        }
        if self.shell.side == Some(Side::Spotify) && !self.shell.ios {
            names.push((Tab::App, "Spotify app"));
        }
        if self.music.ready && !self.music.signed_in && !self.outside() {
            names.push((Tab::SignIn, "Sign in"));
        }
        // Five of them are a tight fit on a narrow phone.
        let size = u * 0.034;
        let words: Vec<f32> = names.iter().map(|n| self.p.text_width(n.1, UI, size, 600)).collect();
        let free = p.tabs.w - u * 0.08 - words.iter().sum::<f32>();
        let pad = (free / names.len() as f32).clamp(u * 0.01, u * 0.07);
        let mut x = u * 0.04;
        names.into_iter().zip(words).map(|((tab, name), w)| {
            let q = rect(x, p.tabs.y + u * 0.018, w + pad * 0.85, u * 0.074);
            x += w + pad;
            (q, tab, name)
        }).collect()
    }

    fn chosen(&self, tab: Tab) -> bool {
        let kind = &self.music.page().kind;
        match tab {
            Tab::App => self.outside(),
            _ if self.outside() => false,
            Tab::Home => *kind == Kind::Home,
            Tab::Library => *kind == Kind::Library,
            Tab::Queue => *kind == Kind::Queue,
            _ => false,
        }
    }

    /// The tabs the drop can lie on.
    fn stops(&mut self, p: &Parts) -> Vec<(Rect, Tab)> {
        self.tabs(p).into_iter().filter(|t| !matches!(t.1, Tab::SignIn | Tab::Back)).map(|t| (t.0, t.1)).collect()
    }

    /// The tab nearest to a finger.
    fn nearest(&mut self, p: &Parts, x: f32) -> Option<(Rect, Tab)> {
        let far = |q: &Rect| (q.x + q.w / 2.0 - x).abs();
        self.stops(p).into_iter().min_by(|a, b| far(&a.0).total_cmp(&far(&b.0)))
    }

    /// Everything in the list and where it is, moved by the page's scroll, and how tall it all is.
    fn places(&self, p: &Parts) -> (Vec<(Rect, What)>, f32) {
        let (u, l) = (p.u, p.list);
        let page = self.music.page();
        let mut out = Vec::new();
        let mut y = 0.0;
        let mut add = |h: f32, what: What| {
            out.push((rect(0.0, l.y + y - page.scroll, l.w, h), what));
            y += h;
        };
        let row = u * 0.145;
        if page.kind == Kind::Queue {
            (0..self.music.queue.len()).for_each(|i| add(row, What::Queued(i)));
        } else if page.load == Load::Waiting {
            add(u * 0.3, What::Say("Loading…".into()));
        } else if let Load::Failed(why) = &page.load {
            add(u * 0.2, What::Say(why.clone()));
            add(u * 0.14, What::Retry);
        } else if page.kind == Kind::Library && !self.music.signed_in {
            add(u * 0.2, What::Say("Sign in to see your libraries here".into()));
            add(u * 0.14, What::SignIn);
        } else if page.shelves.iter().all(|s| s.items.is_empty()) {
            add(u * 0.3, What::Say("Nothing here".into()));
        } else {
            let whole = matches!(page.kind, Kind::List(_) | Kind::Artist(_) | Kind::Shelf | Kind::Library);
            for (n, s) in page.shelves.iter().enumerate().filter(|s| !s.1.items.is_empty()) {
                let lists = s.items.iter().all(|i| i.id.is_empty());
                let few = !whole && !lists && s.items.len() > FEW;
                if !s.title.is_empty() {
                    add(u * 0.12, What::Heading(n, few));
                }
                if !lists && matches!(page.kind, Kind::List(_)) {
                    add(u * 0.14, What::All(n));
                }
                if lists && !whole {
                    add(card(u).1, What::Strip(n));
                } else {
                    (0..if few { FEW } else { s.items.len() }).for_each(|i| add(row, What::Song(n, i)));
                }
            }
        }
        (out, y + u * 0.04)
    }

    fn widest(&self, p: &Parts, strip: usize) -> f32 {
        let n = self.music.page().shelves.get(strip).map_or(0, |s| s.items.len()) as f32;
        (n * card(p.u).0 + p.u * 0.06 - p.list.w).max(0.0)
    }

    fn scroll(&mut self, p: &Parts, strip: Option<usize>, by: f32) {
        match strip {
            Some(n) => {
                let most = self.widest(p, n);
                let x = self.browse.across.entry(n).or_default();
                *x = (*x + by).clamp(0.0, most);
            }
            None => {
                let most = (self.places(p).1 - p.list.h).max(0.0);
                let page = self.music.page_mut();
                page.scroll = (page.scroll + by).clamp(0.0, most);
            }
        }
    }

    // ---- fingers ----

    /// A finger comes down. Returns whether it stopped the list, and so is no touch on a song.
    pub fn press(&mut self, x: f32, y: f32) -> bool {
        self.feel(x, y);
        let stopped = self.press_on(x, y);
        if stopped {
            self.let_go(true);
        }
        stopped
    }
    /// Returns whether the finger moves the list.
    pub fn drag(&mut self, x: f32, y: f32) -> bool {
        let moves = self.drag_on(x, y);
        if moves {
            self.let_go(true);
        }
        moves
    }
    /// The finger leaves at this speed, in pixels a second. No number means Android took the touch away.
    pub fn release(&mut self, vx: f32, vy: f32) -> Tap {
        self.let_go(vx.is_nan() || vy.is_nan());
        self.release_on(vx, vy)
    }

    /// A finger rests in one place. On a song it opens the song's menu; says whether it did.
    pub fn hold(&mut self, x: f32, y: f32) -> bool {
        if !self.browsing() || self.browse.menu.is_some() {
            return false;
        }
        // Signed out of Spotify a touch says what to do first.
        if self.music.service == crate::config::Service::Spotify && !self.music.signed_in {
            return false;
        }
        let p = self.parts(&self.room());
        let queued = self.places(&p).0.into_iter().find_map(|(q, what)| match what {
            What::Queued(i) if p.list.has(x, y) && q.has(x, y) => Some(i),
            _ => None,
        });
        let Some(song) = self.song_at(&p, x, y) else { return false };
        self.let_go(true);
        self.browse.hold = None;
        let mut menu = Menu::new(song, x, y);
        menu.queued = queued;
        self.browse.menu = Some(menu);
        true
    }
    fn song_at(&self, p: &Parts, x: f32, y: f32) -> Option<Item> {
        if let Some(q) = p.mini.filter(|q| q.has(x, y)) {
            return self.music.song().filter(|_| x < mini_buttons(q, p.u).0.x).cloned();
        }
        if !p.list.has(x, y) {
            return None;
        }
        let page = self.music.page();
        let item = match self.places(p).0.into_iter().find(|q| q.0.has(x, y))?.1 {
            What::Song(n, i) => page.shelves[n].items.get(i),
            What::Queued(i) => self.music.queue.get(i),
            What::Strip(n) => {
                let from = x - p.u * 0.05 + self.browse.across.get(&n).copied().unwrap_or(0.0);
                let i = (from / card(p.u).0).floor();
                page.shelves[n].items.get(i as usize).filter(|_| i >= 0.0)
            }
            _ => None,
        };
        item.filter(|i| !i.id.is_empty()).cloned()
    }

    /// The whole menu, the part with its lines, how tall a line is, and the lines.
    fn menu_place(&mut self, r: &Room) -> Option<(Rect, Rect, f32, Vec<(String, Option<Act>)>)> {
        let u = r.u;
        let menu = self.browse.menu.as_mut()?;
        let rows = menu.rows(&self.music);
        let (w, head, row, end, gap) = (u * 0.64, u * 0.155, u * 0.125, u * 0.02, u * 0.03);
        let (top, low) = (r.header.y + r.header.h, r.bar.y);
        let whole = row * rows.len() as f32;
        let view = whole.min((low - top - 2.0 * gap - head - end).clamp(row, row * 6.5));
        menu.scroll = menu.scroll.clamp(0.0, whole - view);
        let h = head + view + end;
        let x = (menu.x - w / 2.0).min(r.page.w - w - gap).max(gap);
        let y = menu.y.min(low - h - gap).max(top + gap);
        Some((rect(x, y, w, h), rect(x, y + head, w, view), row, rows))
    }
    pub(super) fn song_menu(&mut self, r: &Room) {
        if !self.browsing() {
            self.browse.menu = None;
        }
        let Some((all, lines, row, rows)) = self.menu_place(r) else { return };
        let (u, k) = (r.u, self.look);
        let (song, scroll) = self.browse.menu.as_ref().map(|m| (m.song.clone(), m.scroll)).unwrap_or_default();
        // What lies below is out of reach while the menu is open.
        self.p.fill(rect(0.0, 0.0, self.size.0, self.size.1), 0.0, Rgb::BLACK, 0.45);
        self.p.fill(all, u * 0.045, k.line, 1.0);
        self.p.fill(rect(all.x + 1.5, all.y + 1.5, all.w - 3.0, all.h - 3.0), u * 0.043, k.raised, 1.0);
        let (x, room) = (all.x + u * 0.05, all.w - u * 0.1);
        let title = self.cut(&song.title, u * 0.04, 600, room);
        self.label(&title, x, all.y + u * 0.05, u * 0.04, 600, Align::Left, k.text, 1.0);
        let artist = self.cut(&song.artist, u * 0.033, 400, room);
        self.label(&artist, x, all.y + u * 0.1, u * 0.033, 400, Align::Left, k.muted, 1.0);
        self.p.fill(rect(all.x, lines.y - u * 0.012, all.w, 1.5), 0.0, k.line, 1.0);
        self.p.clip(lines);
        for (n, (name, does)) in rows.into_iter().enumerate() {
            let y = lines.y + row * n as f32 - scroll;
            if y + row > lines.y && y < lines.y + lines.h {
                let name = self.cut(&name, u * 0.038, 500, room);
                self.label(&name, x, y + row / 2.0, u * 0.038, 500, Align::Left, if does.is_some() { k.text } else { k.muted }, 1.0);
            }
        }
        self.p.unclip();
    }
    fn menu_line(&mut self, r: &Room, x: f32, y: f32) -> Option<(Rect, Act)> {
        let (_, lines, row, mut rows) = self.menu_place(r)?;
        if !lines.has(x, y) {
            return None;
        }
        let scroll = self.browse.menu.as_ref()?.scroll;
        let n = ((y - lines.y + scroll) / row) as usize;
        let act = (n < rows.len()).then(|| rows.swap_remove(n).1).flatten()?;
        // A line that is half out of sight is only touched where it shows.
        let top = (lines.y + row * n as f32 - scroll).max(lines.y);
        let low = (lines.y + row * (n + 1) as f32 - scroll).min(lines.y + lines.h);
        Some((rect(lines.x + r.u * 0.015, top, lines.w - r.u * 0.03, low - top), act))
    }
    pub(super) fn aim_menu(&mut self, r: &Room, x: f32, y: f32) -> Option<Aim> {
        let c = self.look.text;
        self.menu_line(r, x, y).map(|(q, _)| Aim { r: q, radius: r.u * 0.03, c })
    }
    /// Does what was touched in the menu. A touch beside it only closes it.
    pub(super) fn tap_menu(&mut self, r: &Room, x: f32, y: f32) {
        if let Some((_, act)) = self.menu_line(r, x, y) {
            let artist = act == Act::Artist;
            let stays = self.browse.menu.as_mut().is_some_and(|m| m.act(act, &mut self.music));
            if !stays {
                self.browse.menu = None;
            }
            if artist {
                self.browse.rest();
            }
        } else if self.menu_place(r).is_some_and(|m| !m.0.has(x, y)) {
            self.browse.menu = None;
        }
    }

    fn press_on(&mut self, x: f32, y: f32) -> bool {
        if self.press_song(x, y) {
            return false;
        }
        if self.starting() && self.shell.settings {
            if self.press_bar(x, y) {
                return false;
            }
            return self.press_sheet(x, y);
        }
        (self.browse.hold, self.browse.drop.hold, self.browse.menu_hold) = (None, None, None);
        if self.on_column(x, y) {
            return self.press_sheet(x, y);
        }
        if self.browse.menu.is_some() {
            self.browse.menu_hold = Some(y);
            return false;
        }
        if self.press_bar(x, y) {
            return false;
        }
        let s = &self.shell;
        if self.starting() && s.side.is_some() && s.grown() && !self.signing {
            let p = self.parts(&self.room());
            if self.stops(&p).iter().any(|t| t.0.has(x, y)) {
                self.browse.drop.hold = Some((x, false));
                return false;
            }
        }
        let moved = std::mem::take(&mut self.browse.speed) != 0.0;
        if self.browsing() {
            let p = self.parts(&self.room());
            if p.list.has(x, y) {
                let strip = self.places(&p).0.into_iter().find_map(|(r, w)| match w {
                    What::Strip(n) if r.has(x, y) => Some(n),
                    _ => None,
                });
                self.browse.hold = Some(Hold { x, y, strip, sideways: None });
                return moved;
            }
        }
        false
    }
    fn drag_on(&mut self, x: f32, y: f32) -> bool {
        if self.drag_song(x) {
            return true;
        }
        if let (Some(menu), Some(last)) = (&mut self.browse.menu, &mut self.browse.menu_hold) {
            menu.scroll += *last - y;
            *last = y;
            return true;
        }
        if self.drag_bar(y) {
            return true;
        }
        if let Some(h) = &mut self.browse.drop.hold {
            *h = (x, true);
            return true;
        }
        if self.starting() && (self.shell.settings || self.shell.sheet.held()) {
            return self.drag_sheet(x, y);
        }
        if !self.browsing() {
            self.browse.hold = None;
        }
        let Some(h) = &mut self.browse.hold else { return false };
        let (dx, dy) = (h.x - x, h.y - y);
        let sideways = *h.sideways.get_or_insert(h.strip.is_some() && dx.abs() > dy.abs());
        (h.x, h.y) = (x, y);
        let strip = h.strip.filter(|_| sideways);
        let p = self.parts(&self.room());
        self.scroll(&p, strip, if sideways { dx } else { dy });
        true
    }
    fn release_on(&mut self, vx: f32, vy: f32) -> Tap {
        let taken = vx.is_nan() || vy.is_nan();
        if let Some(tap) = self.release_song(taken) {
            return tap;
        }
        let (vx, vy) = if taken { (0.0, 0.0) } else { (vx, vy) };
        self.release_bar(vy, taken);
        let finger = self.browse.drop.finger();
        self.browse.drop.hold = None;
        if let Some(x) = finger.filter(|_| !taken) {
            let p = self.parts(&self.room());
            if let Some((_, tab)) = self.nearest(&p, x).filter(|t| !self.chosen(t.1)) {
                return self.choose(tab);
            }
        }
        self.release_sheet(vy);
        if let Some(Hold { strip, sideways: Some(s), .. }) = self.browse.hold.take() {
            self.browse.speed = if s { -vx } else { -vy };
            self.browse.strip = strip.filter(|_| s);
        }
        Tap::Nothing
    }

    // ---- drawing ----

    pub(super) fn cut(&mut self, s: &str, size: f32, weight: i32, room: f32) -> String {
        if self.p.text_width(s, UI, size, weight) <= room {
            return s.to_string();
        }
        let key = (s.to_string(), (size * 4.0) as u32 * 1000 + weight as u32, room as u32);
        if let Some(c) = self.browse.cut.get(&key) {
            return c.clone();
        }
        let letters: Vec<char> = s.chars().collect();
        let (mut fits, mut not) = (0, letters.len());
        let short = |n: usize| letters[..n].iter().collect::<String>().trim_end().to_string() + "…";
        while not - fits > 1 {
            let n = (fits + not) / 2;
            if self.p.text_width(&short(n), UI, size, weight) <= room { fits = n } else { not = n }
        }
        if self.browse.cut.len() > 800 {
            self.browse.cut.clear();
        }
        self.browse.cut.insert(key, short(fits));
        short(fits)
    }

    fn picture(&mut self, url: &str, r: Rect, radius: f32, a: f32) {
        self.p.fill(r, radius, self.look.line, a);
        if let Some((id, _)) = self.thumbs.get(url, SMALL) {
            self.p.picture(id, r, radius, a);
        }
    }

    fn words(&mut self, i: &Item, x: f32, mid: f32, w: f32, u: f32, on: bool, a: f32) {
        let title = self.cut(&i.title, u * 0.039, 600, w);
        let y = if i.artist.is_empty() { mid } else { mid - u * 0.026 };
        self.label(&title, x, y, u * 0.039, 600, Align::Left, if on { self.look.accent } else { self.look.text }, a);
        if !i.artist.is_empty() {
            let artist = self.cut(&i.artist, u * 0.032, 400, w);
            self.label(&artist, x, mid + u * 0.029, u * 0.032, 400, Align::Left, self.look.muted, a);
        }
    }

    fn row(&mut self, i: &Item, q: Rect, u: f32, on: bool, a: f32) {
        let (n, mid) = (u * 0.115, q.y + q.h / 2.0);
        if on && self.look.you {
            self.p.fill(rect(u * 0.02, q.y + u * 0.005, q.w - u * 0.04, q.h - u * 0.01), u * 0.036, self.look.pick, a);
        }
        self.picture(&i.art, rect(u * 0.05, mid - n / 2.0, n, n), u * 0.014, a);
        let x = u * 0.2;
        let mut end = q.w - u * 0.05;
        if i.duration > 0.0 {
            self.label(&super::clock(i.duration), end, mid, u * 0.03, 400, Align::Right, self.look.muted, a);
            end -= u * 0.11;
        }
        self.words(i, x, mid, end - x, u, on, a);
    }

    /// The page itself, which also shows below the bars.
    fn songs(&mut self, p: &Parts, r: &Room, a: f32) {
        let u = p.u;
        let playing = self.music.song().map(|s| s.id.clone()).unwrap_or_default();
        let (low, high) = (0.0, r.bar.y + r.bar.h);
        let (whole, mut seen) = (a, 0);
        for (mut q, what) in self.places(p).0 {
            if q.y > high || q.y + q.h < low {
                continue;
            }
            // In Material the rows come in one after the other.
            let come = self.arrived(seen);
            seen += 1;
            q.y += u * 0.06 * (1.0 - come);
            let a = whole * come;
            let mid = q.y + q.h / 2.0;
            match what {
                What::Heading(n, more) => {
                    let title = self.music.page().shelves[n].title.clone();
                    let title = self.cut(&title, u * 0.046, 600, q.w - u * if more { 0.33 } else { 0.1 });
                    self.label(&title, u * 0.05, mid + u * 0.01, u * 0.046, 600, Align::Left, self.look.text, a);
                    if more {
                        self.label("Show all", q.w - u * 0.05, mid + u * 0.01, u * 0.034, 600, Align::Right, self.look.accent, a);
                    }
                }
                What::Song(n, i) => {
                    let item = self.music.page().shelves[n].items[i].clone();
                    self.row(&item, q, u, !item.id.is_empty() && item.id == playing, a);
                }
                What::Queued(i) => {
                    let item = self.music.queue[i].clone();
                    self.row(&item, q, u, i == self.music.at, a);
                }
                What::Strip(n) => {
                    let (step, x0) = (card(u).0, u * 0.05 - self.browse.across.get(&n).copied().unwrap_or(0.0));
                    for i in 0..self.music.page().shelves[n].items.len() {
                        let x = x0 + step * i as f32;
                        if x + step < 0.0 || x > q.w {
                            continue;
                        }
                        let item = self.music.page().shelves[n].items[i].clone();
                        let w = step - u * 0.03;
                        self.picture(&item.art, rect(x, q.y, w, w), u * 0.02, a);
                        self.words(&item, x, q.y + w + u * 0.07, w, u, false, a);
                    }
                }
                What::All(_) => {
                    let [all, mixed] = pair(q, u);
                    self.button(all, "Play", true);
                    self.button(mixed, "Shuffle", false);
                }
                What::Say(s) if self.look.you && s == "Loading…" => self.loader(q.w / 2.0, mid, u * 0.045, a),
                What::Say(s) => {
                    let s = self.cut(&s, u * 0.038, 400, q.w - u * 0.1);
                    self.label(&s, q.w / 2.0, mid, u * 0.038, 400, Align::Center, self.look.muted, a);
                }
                What::Retry | What::SignIn => {
                    let label = if what == What::Retry { "Try again" } else { "Sign in" };
                    self.button(rect(q.w / 2.0 - u * 0.2, q.y, u * 0.4, u * 0.115), label, true);
                }
            }
        }
    }

    /// Returns whether it still moves.
    pub(super) fn draw_browse(&mut self, r: &Room, a: f32) -> bool {
        let p = self.parts(r);
        let u = p.u;
        let dt = self.browse.last.elapsed().as_secs_f32().min(0.05);
        self.browse.last = Instant::now();
        let speed = self.browse.speed;
        if speed != 0.0 {
            self.scroll(&p, self.browse.strip, speed * dt);
            let slower = speed * (-DRAG * dt).exp();
            self.browse.speed = if slower.abs() < REST { 0.0 } else { slower };
        }
        // A page that became shorter pulls its end back into view.
        self.scroll(&p, None, 0.0);

        let turning = self.turn_page(p.list.y);
        if !self.outside() {
            self.songs(&p, r, a);
        }
        // The list fades out below the name and behind Android's own bar.
        let end = p.tabs.y + p.tabs.h;
        self.p.fill(r.header, 0.0, self.look.bg, a);
        self.p.gradient(rect(0.0, r.header.h, r.page.w, end - r.header.h), (self.look.bg, a), (self.look.bg, 0.0));
        let low = r.bar.y + r.bar.h;
        self.p.gradient(rect(0.0, r.bar.y, r.page.w, low - r.bar.y), (self.look.bg, 0.0), (self.look.bg, a));
        self.behind();

        if !self.outside() {
            self.pane(p.field, p.field.h / 2.0, self.look.card, 0.4, a);
            let query = if let Kind::Search(q) = &self.music.page().kind { Some(q.clone()) } else { None };
            let (text, c) = match query {
                Some(q) => (q, self.look.text),
                None => (format!("Search {}", self.music.service.name()), self.look.muted),
            };
            let (mid, d) = (p.field.y + p.field.h / 2.0, u * 0.016);
            let x = p.field.x + u * 0.055;
            self.p.ring(x, mid - d * 0.25, d, u * 0.006, self.look.muted, a);
            self.p.line((x + d * 0.75, mid + d * 0.5), (x + d * 1.5, mid + d * 1.25), u * 0.006, self.look.muted, a);
            let text = self.cut(&text, u * 0.038, 400, p.field.w - u * 0.15);
            self.label(&text, p.field.x + u * 0.1, mid, u * 0.038, 400, Align::Left, c, a);
        }
        let tabs = self.tabs(&p);
        // One pane holds all tabs.
        if let (Some(first), Some(last)) = (tabs.first(), tabs.last()) {
            let d = u * 0.012;
            let (x, mut end) = (first.0.x - d, last.0.x + last.0.w + d);
            let (mut y, mut high) = (first.0.y - d, first.0.h + 2.0 * d);
            let mut x = x;
            if first.1 == Tab::Back {
                let page = self.music.page();
                let title = if page.title.is_empty() { "Back".to_string() } else { page.title.clone() };
                let title = self.cut(&title, u * 0.046, 600, p.tabs.w - u * 0.22);
                (x, y, high) = (u * 0.03, p.tabs.y + u * 0.006, u * 0.098);
                end = u * 0.14 + self.p.text_width(&title, UI, u * 0.046, 600) + u * 0.045;
            }
            self.pane(rect(x, y, end - x, high), high / 2.0, self.look.raised, 0.45, a);
        }
        // The drop lies on the chosen tab, or follows the finger along all of them.
        let mut place = tabs.iter().find(|t| self.chosen(t.1)).map(|t| t.0);
        if let Some(x) = self.browse.drop.finger() {
            let stops = self.stops(&p);
            if let (Some(near), Some(a), Some(b)) = (self.nearest(&p, x), stops.first(), stops.last()) {
                let w = near.0.w;
                let left = (x - w / 2.0).clamp(a.0.x, (b.0.x + b.0.w - w).max(a.0.x));
                place = Some(rect(left, near.0.y, w, near.0.h));
            }
        }
        let (mut sliding, mut drop, mut lift) = (false, None, 0.0);
        if let Some(q) = place {
            sliding = self.browse.drop.step(q, u, dt);
            lift = self.browse.drop.lifted();
            let s = self.browse.drop.shape(q, u);
            if self.look.you || self.look.flat {
                lift = 0.0;
                self.p.fill(s, s.h / 2.0, self.look.pick, a);
            } else {
                if lift > 0.01 {
                    self.p.glass(s, s.h / 2.0, self.look.text, 0.12, a * lift);
                }
                self.p.fill(s, s.h / 2.0, self.look.text, a * (1.0 - 0.86 * lift));
            }
            drop = Some(s);
        } else {
            self.browse.drop.hide();
        }
        for (q, tab, name) in tabs {
            let mid = q.y + q.h / 2.0;
            if tab == Tab::Back {
                let (x, d) = (u * 0.07, u * 0.02);
                self.p.line((x, mid), (x + d, mid - d), u * 0.007, self.look.text, a);
                self.p.line((x, mid), (x + d, mid + d), u * 0.007, self.look.text, a);
                let page = self.music.page();
                let title = if page.title.is_empty() { "Back".to_string() } else { page.title.clone() };
                let title = self.cut(&title, u * 0.046, 600, p.tabs.w - u * 0.22);
                self.label(&title, u * 0.14, mid, u * 0.046, 600, Align::Left, self.look.text, a);
                continue;
            }
            // Words change colour as the drop passes over them.
            let under = drop.map_or(0.0, |s| ((s.x + s.w).min(q.x + q.w) - s.x.max(q.x)).max(0.0) / q.w).min(1.0);
            let c = if tab == Tab::SignIn { self.look.accent } else { self.look.muted.mix(self.look.on_pick.mix(self.look.text, lift), under) };
            self.label(name, q.x + q.w / 2.0, mid, u * 0.034, 500, Align::Center, c, a);
        }
        if self.outside() {
            return sliding;
        }

        let saying = self.music.settle();
        if let Some(q) = p.note {
            let s = self.cut(&self.music.note.clone(), u * 0.032, 500, q.w - u * 0.1);
            let wide = self.p.text_width(&s, UI, u * 0.032, 500) + u * 0.07;
            let high = q.h - u * 0.014;
            self.pane(rect((q.w - wide) / 2.0, q.y + u * 0.007, wide, high), high / 2.0, self.look.raised, 0.55, a);
            self.label(&s, q.w / 2.0, q.y + q.h / 2.0, u * 0.032, 500, Align::Center, self.look.accent, a);
        }
        if let (Some(q), Some(song)) = (p.mini, self.music.song().cloned()) {
            let g = floating(q, u);
            self.pane(g, u * 0.034, self.look.raised, 0.45, a);
            let part = self.music.position() / self.music.length().max(1.0);
            let (t, x, w) = (u * 0.006, g.x + u * 0.034, g.w - u * 0.068);
            if self.look.you {
                self.wavy(rect(x, g.y + g.h - t * 2.0, w, t), u, part, false, a);
            } else {
                self.p.fill(rect(x, g.y + g.h - t * 1.5, w, t), t / 2.0, self.look.text, 0.14 * a);
                self.p.fill(rect(x, g.y + g.h - t * 1.5, (w * part.clamp(0.0, 1.0)).max(t), t), t / 2.0, self.look.accent, a);
            }
            let (n, mid) = (u * 0.105, q.y + q.h / 2.0);
            self.picture(&song.art, rect(u * 0.05, mid - n / 2.0, n, n), u * 0.014, a);
            let (toggle, next) = mini_buttons(q, u);
            self.words(&song, u * 0.19, mid, toggle.x - u * 0.2, u, false, a);
            let icon = if self.music.playing { Icon::Pause } else { Icon::Play };
            if self.look.you {
                self.play_button(around(toggle, u * 0.046), self.music.playing, a);
            } else {
                self.p.circle(toggle.x + toggle.w / 2.0, mid, u * 0.046, self.look.text, a);
                self.p.icon(icon, toggle.x + toggle.w / 2.0, mid, u * 0.02, self.look.on_main, a);
            }
            self.p.icon(Icon::Next, next.x + next.w / 2.0, mid, u * 0.024, self.look.text, a);
        }
        sliding || turning || saying || self.browse.speed != 0.0 || (self.look.you && self.music.playing)
    }

    // ---- touches ----

    /// What a finger is on, for the ripple.
    pub(super) fn aim_browse(&mut self, r: &Room, x: f32, y: f32) -> Option<Aim> {
        let (p, k) = (self.parts(r), self.look);
        let u = p.u;
        let aim = |r: Rect, radius: f32, c| Some(Aim { r, radius, c });
        if let Some((q, tab, _)) = self.tabs(&p).into_iter().find(|t| t.0.has(x, y)) {
            let d = u * 0.049;
            return if tab == Tab::Back { aim(rect(u * 0.03, p.tabs.y + u * 0.006, 2.0 * d, 2.0 * d), d, k.text) } else { aim(q, q.h / 2.0, k.text) };
        }
        if self.outside() {
            return None;
        }
        if p.field.has(x, y) {
            return aim(p.field, p.field.h / 2.0, k.text);
        }
        if let Some(q) = p.mini.filter(|q| q.has(x, y)) {
            let (toggle, next) = mini_buttons(q, u);
            let d = u * 0.046;
            return match () {
                _ if toggle.has(x, y) => aim(around(toggle, d), d, k.on_main),
                _ if next.has(x, y) => aim(around(next, d), d, k.text),
                _ => aim(floating(q, u), u * 0.034, k.text),
            };
        }
        if !p.list.has(x, y) {
            return None;
        }
        let (q, what) = self.places(&p).0.into_iter().find(|q| q.0.has(x, y))?;
        match what {
            What::Song(..) | What::Queued(_) | What::Heading(_, true) => aim(rect(u * 0.02, q.y + u * 0.005, q.w - u * 0.04, q.h - u * 0.01), u * 0.036, k.text),
            What::Strip(n) => {
                let (step, x0) = (card(u).0, u * 0.05 - self.browse.across.get(&n).copied().unwrap_or(0.0));
                let i = ((x - x0) / step).floor();
                let real = i >= 0.0 && (i as usize) < self.music.page().shelves[n].items.len();
                aim(rect(x0 + i * step, q.y, step - u * 0.03, q.h - u * 0.02), u * 0.02, k.text).filter(|_| real)
            }
            What::All(_) => pair(q, u).into_iter().zip([k.on_main, k.text]).find(|b| b.0.has(x, y)).and_then(|(b, c)| aim(b, b.h / 2.0, c)),
            What::Retry | What::SignIn => {
                let b = rect(q.w / 2.0 - u * 0.2, q.y, u * 0.4, u * 0.115);
                aim(b, b.h / 2.0, k.on_main).filter(|_| b.has(x, y))
            }
            _ => None,
        }
    }

    pub(super) fn tap_browse(&mut self, r: &Room, x: f32, y: f32) -> Tap {
        let p = self.parts(r);
        if let Some((_, tab, _)) = self.tabs(&p).into_iter().find(|t| t.0.has(x, y)) {
            return self.choose(tab);
        }
        if self.outside() {
            return self.tap_app(r, x, y);
        }
        if p.field.has(x, y) {
            return Tap::Type;
        }
        if let Some(q) = p.mini.filter(|q| q.has(x, y)) {
            let (toggle, next) = mini_buttons(q, p.u);
            if toggle.has(x, y) {
                self.music.command(crate::media::Command::Toggle);
            } else if next.has(x, y) {
                self.music.command(crate::media::Command::Next);
            } else {
                return Tap::ShowPlayer;
            }
            return Tap::Nothing;
        }
        if !p.list.has(x, y) {
            return Tap::Nothing;
        }
        let Some((q, what)) = self.places(&p).0.into_iter().find(|q| q.0.has(x, y)) else { return Tap::Nothing };
        match what {
            What::Heading(n, true) => {
                self.browse.rest();
                self.music.open_shelf(n);
            }
            What::Song(n, i) => return self.pick(n, i),
            What::Strip(n) => {
                let from = x - p.u * 0.05 + self.browse.across.get(&n).copied().unwrap_or(0.0);
                let i = (from / card(p.u).0).floor();
                if i >= 0.0 && (i as usize) < self.music.page().shelves[n].items.len() {
                    return self.pick(n, i as usize);
                }
            }
            What::Queued(i) => {
                self.music.play_queued(i);
                return Tap::ShowPlayer;
            }
            What::All(n) => {
                let [all, mixed] = pair(q, p.u);
                if self.signed_out() || !all.has(x, y) && !mixed.has(x, y) {
                    return Tap::Nothing;
                }
                if mixed.has(x, y) {
                    self.music.shuffle = true;
                }
                let items = self.music.page().shelves[n].items.clone();
                self.music.play_all(&items);
                self.keep_modes();
                return Tap::ShowPlayer;
            }
            What::Retry => self.music.fetch(),
            What::SignIn if (x - q.w / 2.0).abs() < p.u * 0.2 => return Tap::SignIn,
            _ => {}
        }
        Tap::Nothing
    }

    /// Spotify plays nothing for a visitor. Says so if that is the case.
    fn signed_out(&mut self) -> bool {
        let out = self.music.service == crate::config::Service::Spotify && self.music.ready && !self.music.signed_in;
        if out {
            self.music.note = "Sign in to Spotify to play songs".into();
        }
        out
    }
    /// Plays a song, or opens a list.
    fn pick(&mut self, shelf: usize, i: usize) -> Tap {
        let page = self.music.page();
        let items = &page.shelves[shelf].items;
        let item = items[i].clone();
        if item.id.is_empty() {
            self.browse.rest();
            self.music.open(Kind::List(item.list));
            return Tap::Nothing;
        }
        if self.signed_out() {
            return Tap::Nothing;
        }
        let page = self.music.page();
        if matches!(page.kind, Kind::List(_) | Kind::Artist(_) | Kind::Shelf) {
            let items = page.shelves[shelf].items.clone();
            self.music.play_list(&items, i);
        } else {
            self.music.play_song(item);
        }
        Tap::ShowPlayer
    }

    fn choose(&mut self, tab: Tab) -> Tap {
        self.browse.rest();
        let kind = match tab {
            Tab::App => {
                self.shell.app = true;
                return Tap::Nothing;
            }
            Tab::SignIn => return Tap::SignIn,
            Tab::Back => {
                self.music.back();
                return Tap::Nothing;
            }
            Tab::Home => Kind::Home,
            Tab::Library => Kind::Library,
            Tab::Queue => Kind::Queue,
        };
        let was_app = std::mem::take(&mut self.shell.app);
        let side = self.shell.side.unwrap_or(Side::YouTubeMusic);
        if self.music.service != side.service() {
            self.take_over(side);
            return side.start();
        }
        if !was_app || self.music.page().kind != kind {
            self.music.open(kind);
        }
        Tap::Nothing
    }

    /// Lets this side's service play from here on.
    pub(super) fn take_over(&mut self, side: Side) {
        if self.music.service != side.service() {
            self.music.clear(side.service());
            self.browse.rest();
        }
    }

    pub fn search_for(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.browse.rest();
            self.music.open(Kind::Search(text.into()));
        }
    }

    /// Hands the built-in player's song to the lyrics and cover search.
    pub(super) fn follow_music(&mut self) {
        if self.access == Access::Own {
            self.take_song();
        }
    }
    pub(super) fn take_song(&mut self) {
        let (Some(t), Some(art)) = (self.music.track(), self.music.song().map(|s| s.art.clone())) else { return };
        let same = t.title == self.track.title && t.artist == self.track.artist;
        if !same || t.duration > 1.0 && (t.duration - self.track.duration).abs() > 1.5 {
            self.set_track(t.clone(), None);
        }
        if self.small.is_none() {
            if let Some(c) = self.thumbs.get(&art, crate::thumbs::LARGE).map(|c| c.1.clone()) {
                self.set_track(Track { duration: self.track.duration, ..t }, Some(c));
            }
        }
    }
}
use crate::lyrics::Track;

fn mini_buttons(q: Rect, u: f32) -> (Rect, Rect) {
    let one = |x: f32| rect(x, q.y, u * 0.13, q.h);
    (one(q.w - u * 0.28), one(q.w - u * 0.15))
}


#[cfg(test)]
mod tests {
    use super::super::tests::{SCREENS, player};
    use super::*;
    use crate::config::Service;
    use serde_json::json;

    fn open(w: f32, h: f32) -> Player {
        let mut p = player();
        p.size = (w, h);
        p.access = Access::Nothing;
        p.shell.stay(Side::YouTubeMusic);
        p.music.receive(r#"{"type":"ready","signed_in":false}"#);
        let n = p.music.take_messages().iter().find(|m| m["do"] == "get").unwrap()["n"].clone();
        let song = |i: usize| json!({"id": format!("s{i}"), "title": format!("Song {i}"), "artist": "Someone", "duration": 200});
        let list = |i: usize| json!({"list": format!("VL{i}"), "title": format!("List {i}")});
        let shelves = json!([
            {"title": "Songs", "items": (0..20).map(song).collect::<Vec<_>>()},
            {"title": "Lists", "items": (0..20).map(list).collect::<Vec<_>>()},
            {"title": "More", "items": (20..40).map(song).collect::<Vec<_>>()},
        ]);
        p.music.receive(&json!({"type": "page", "n": n, "page": {"shelves": shelves}}).to_string());
        p
    }
    fn find(p: &Player, want: What) -> (f32, f32) {
        let q = p.places(&p.parts(&p.room())).0.into_iter().find(|q| q.1 == want).unwrap().0;
        (q.x + p.parts(&p.room()).u * 0.1, q.y + q.h / 2.0)
    }

    #[test]
    fn everything_fits_and_leaves_room_for_songs() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            p.music.play_song(Item { id: "a".into(), title: "A".into(), ..Item::default() });
            p.music.note = "Something".into();
            let q = p.parts(&p.room());
            assert!(q.list.h > q.u * 0.29, "only {} for songs on {w}x{h}", q.list.h);
            for side in [Side::YouTubeMusic, Side::Spotify] {
                p.shell.stay(side);
                p.music.service = side.service();
                let tabs = p.tabs(&q);
                assert!(tabs.windows(2).all(|t| t[0].0.x + t[0].0.w <= t[1].0.x + 0.5));
                assert!(tabs.iter().all(|t| t.0.x + t.0.w <= w), "tabs leave the screen on {w}x{h}");
            }
            p.frame(w, h, 0.0, false);
        }
    }

    #[test]
    fn a_touched_song_plays_and_opens_the_player() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            let (x, y) = find(&p, What::Song(0, 0));
            assert_eq!(p.tap(x, y), Tap::ShowPlayer);
            assert_eq!(p.music.song().unwrap().id, "s0");
        }
    }

    #[test]
    fn a_finger_resting_on_a_song_opens_its_menu() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            let r = p.room();
            let line = |p: &mut Player, n: f32| {
                let (all, lines, row, _) = p.menu_place(&r).unwrap();
                assert!(all.x >= 0.0 && all.x + all.w <= w && all.y >= r.header.h && all.y + all.h <= r.bar.y, "the menu leaves {w}x{h}");
                (lines.x + lines.w / 2.0, lines.y + row * (n + 0.5))
            };
            // A list has no menu.
            let (x, y) = find(&p, What::Strip(1));
            assert!(!p.hold(x, y));
            let (x, y) = find(&p, What::Song(0, 1));
            assert!(!p.press(x, y));
            assert!(p.hold(x, y));
            p.release(f32::NAN, f32::NAN);
            assert!(p.music.queue.is_empty());
            p.frame(w, h, 0.0, false);
            // The list below stays where it is, and the back button closes only the menu.
            let before = p.music.page().scroll;
            p.press(x, y);
            p.drag(x, y - 300.0);
            p.release(0.0, -900.0);
            assert_eq!((p.music.page().scroll, p.browse.speed), (before, 0.0));
            assert_eq!(p.back(), Tap::Nothing);
            assert!(p.browse.menu.is_none() && p.starting());
            // Neither does a touch beside it play anything.
            p.hold(x, y);
            assert_eq!(p.tap(w - 2.0, r.header.h + 2.0), Tap::Nothing);
            assert!(p.browse.menu.is_none() && p.music.queue.is_empty());
            p.hold(x, y);
            let (mx, my) = line(&mut p, 0.0);
            assert_eq!(p.tap(mx, my), Tap::Nothing);
            assert_eq!(p.music.queue.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["s1"]);
            p.hold(x, y);
            let (mx, my) = line(&mut p, 4.0);
            p.tap(mx, my);
            assert_eq!(p.music.page().kind, Kind::Artist("s1".into()));
            p.back();
            assert_eq!(p.music.page().kind, Kind::Home);
        }
    }

    #[test]
    fn songs_leave_the_queue_through_their_menu() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            let songs = p.music.page().shelves[0].items[..4].to_vec();
            p.music.play_list(&songs, 0);
            p.music.open(Kind::Queue);
            let (x, y) = find(&p, What::Queued(1));
            assert!(p.hold(x, y));
            let r = p.room();
            p.browse.menu.as_mut().unwrap().scroll = 1e6;
            let (_, lines, row, rows) = p.menu_place(&r).unwrap();
            assert_eq!(rows.last().unwrap().0, "Remove from queue");
            p.tap(lines.x + lines.w / 2.0, lines.y + lines.h - row / 2.0);
            assert_eq!(p.music.queue.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["s0", "s2", "s3"]);
        }
    }

    #[test]
    fn a_whole_list_plays_in_order_or_mixed() {
        for (w, h) in SCREENS {
            for mixed in [false, true] {
                let mut p = open(w, h);
                p.music.open(Kind::List("VL0".into()));
                let n = p.music.take_messages().iter().rev().find(|m| m["do"] == "get").unwrap()["n"].clone();
                let songs: Vec<_> = (0..30).map(|i| json!({"id": format!("s{i}"), "title": format!("Song {i}"), "duration": 200})).collect();
                p.music.receive(&json!({"type": "page", "n": n, "page": {"shelves": [{"title": "", "items": songs}]}}).to_string());
                p.frame(w, h, 0.0, false);
                let q = p.places(&p.parts(&p.room())).0.into_iter().find(|q| q.1 == What::All(0)).unwrap().0;
                let b = pair(q, p.room().u)[mixed as usize];
                assert_eq!(p.tap(b.x + b.w / 2.0, b.y + b.h / 2.0), Tap::ShowPlayer);
                let ids: Vec<_> = p.music.queue.iter().map(|i| i.id.clone()).collect();
                assert_eq!((ids.len(), p.music.shuffle, p.cfg.shuffle), (30, mixed, mixed));
                assert_eq!(ids == (0..30).map(|i| format!("s{i}")).collect::<Vec<_>>(), !mixed);
            }
        }
    }

    #[test]
    fn a_list_opens_and_the_back_button_returns() {
        let mut p = open(1080.0, 2400.0);
        let (x, y) = find(&p, What::Strip(1));
        assert_eq!(p.tap(x, y), Tap::Nothing);
        assert_eq!(p.music.page().kind, Kind::List("VL0".into()));
        assert_eq!(p.back(), Tap::Nothing);
        assert_eq!(p.music.page().kind, Kind::Home);
        let (_, y) = find(&p, What::Heading(0, true));
        p.tap(1000.0, y);
        assert_eq!((p.music.page().kind.clone(), p.music.page().shelves[0].items.len()), (Kind::Shelf, 20));
        // A song from a full list is followed by the rest of that list.
        let (x, y) = find(&p, What::Song(0, 1));
        p.tap(x, y);
        assert_eq!((p.music.queue.len(), p.music.at), (20, 1));
    }

    #[test]
    fn fingers_move_the_list_and_never_past_its_ends() {
        let mut p = open(1080.0, 2400.0);
        assert!(!p.press(500.0, 1500.0));
        assert!(p.drag(500.0, 1000.0));
        assert!(p.music.page().scroll > 0.0);
        for _ in 0..40 {
            p.drag(500.0, 1500.0);
            p.press(500.0, 1500.0);
            p.drag(500.0, 500.0);
        }
        let q = p.parts(&p.room());
        assert_eq!(p.music.page().scroll, p.places(&q).1 - q.list.h);
        p.release(0.0, 3000.0);
        assert!(p.press(500.0, 1500.0), "a finger on a moving list only stops it");
        p.press(500.0, 1500.0);
        p.drag(500.0, 9000.0);
        assert_eq!(p.music.page().scroll, 0.0);
        let (x, y) = find(&p, What::Strip(1));
        p.press(x + 500.0, y);
        p.drag(x, y + 5.0);
        assert!(p.browse.across[&1] > 400.0 && p.music.page().scroll == 0.0);
        // Outside the list nothing moves.
        p.press(500.0, 20.0);
        assert!(!p.drag(500.0, 400.0));
    }

    #[test]
    fn the_drop_follows_a_finger_and_chooses_where_it_is_let_go() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            let q = p.parts(&p.room());
            let mid = |t: &(Rect, Tab)| (t.0.x + t.0.w / 2.0, t.0.y + t.0.h / 2.0);
            let stops = p.stops(&q);
            let ((x0, y), (x1, _)) = (mid(&stops[0]), mid(&stops[1]));
            // Taken away by Android: nothing is chosen.
            assert!(!p.press(x0, y) && p.drag(x1, y));
            p.release(f32::NAN, f32::NAN);
            assert!(p.music.page().kind == Kind::Home && p.browse.drop.hold.is_none());
            assert!(!p.press(x0, y) && p.drag(x1, y + 300.0));
            p.frame(w, h, 0.0, false);
            assert_eq!(p.release(0.0, 0.0), Tap::Nothing);
            assert_eq!(p.music.page().kind, Kind::Library);
            // Without movement it stays a touch.
            p.press(x0, y);
            p.release(0.0, 0.0);
            assert_eq!(p.music.page().kind, Kind::Library);
            p.tap(x0, y);
            assert_eq!(p.music.page().kind, Kind::Home);
        }
    }

    #[test]
    fn spotify_plays_here_or_in_its_app() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        p.shell.close();
        assert_eq!(p.tap(w / 2.0, h * 0.8), Tap::StartSpotify);
        assert!(p.music.service == Service::Spotify && !p.outside());
        p.shell.stay(Side::Spotify);
        assert_eq!(p.choose(Tab::App), Tap::Nothing);
        assert!(p.outside());
        assert_eq!(p.choose(Tab::Home), Tap::Nothing);
        assert!(!p.outside());
        // Coming back from Spotify's app while YouTube Music is the one that plays here.
        p.music.clear(Service::YouTubeMusic);
        assert!(p.outside());
        assert_eq!(p.choose(Tab::Home), Tap::StartSpotify);
        assert!(p.music.service == Service::Spotify);
    }

    #[test]
    fn the_song_reaches_the_lyrics() {
        let mut p = open(1080.0, 2400.0);
        p.music.play_song(Item { id: "a".into(), title: "!".into(), artist: "!".into(), duration: 100.0, ..Item::default() });
        p.set_access(Access::Own);
        p.follow_music();
        assert_eq!((p.track.title.as_str(), p.track.duration), ("!", 100.0));
        let turn = p.turn;
        p.follow_music();
        assert_eq!(p.turn, turn);
        // Its buttons work without Android's help.
        let l = super::super::layout(1080.0, 2400.0);
        assert_eq!(p.tap(l.next.x + 5.0, l.next.y + 5.0), Tap::Nothing);
        assert_eq!(p.tap(l.source.x + 5.0, l.source.y + 5.0), Tap::Browse);
    }

    #[test]
    fn long_titles_are_cut_to_fit() {
        let mut p = open(1080.0, 2400.0);
        let s = p.cut("A very long title that goes on and on", 40.0, 600, 300.0);
        assert!(s.ends_with('…') && p.p.text_width(&s, UI, 40.0, 600) <= 300.0 && s.chars().count() > 5);
        assert_eq!(p.cut("Short", 40.0, 600, 300.0), "Short");
    }
}
