//! The left of the window for YouTube Music: search, lists of songs, the queue and the controls, all
//! drawn here. Immediate mode, like the settings column.
use crate::config::{Design, LONGEST, Palette, Repeat, Rgb};
use crate::lyrics;
use crate::media::{self, Command, Cover};
use crate::menu::Menu;
use crate::motion::{Feel, Motion, ease_out, key};
use crate::music::{Item, Kind, Load, Player, Shelf};
use crate::painter::{Align, Painter, rect};
use crate::panel::{Input, Shift, UI, Ui, lamp};
use crate::scene::{ICONS, clock};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TOP: f32 = 60.0;
const BOTTOM: f32 = 88.0;
/// Height of the strip left above Google's sign-in.
pub const STRIP: f32 = 48.0;
const EDGE: f32 = 24.0;
const ROW: f32 = 54.0;
const CARD_W: f32 = 148.0;
/// Height of the text below a card's cover.
const CARD_TEXT: f32 = 52.0;
const GAP: f32 = 16.0;
const BEST_SONGS: usize = 5;
/// The menu of a song: its width, the part with the title, and each line.
const MENU_W: f32 = 236.0;
const MENU_HEAD: f32 = 58.0;
const MENU_ROW: f32 = 36.0;

/// Something only the window itself can do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    SignIn,
    SignOut,
    CancelSignIn,
}

enum Todo {
    Song(Item),
    List(Vec<Item>, usize),
    /// From its start, or shuffled.
    All(Vec<Item>),
    Shuffled(Vec<Item>),
    Queued(usize),
    /// The next choice of the sleep timer, or so many minutes.
    Stop,
    StopAfter(u32),
    Open(Kind),
    Shelf(usize),
    Retry,
}

// ---- cover thumbnails ----

const THUMB: u32 = 192;
/// About 150 KB each.
const THUMBS: usize = 90;

/// An address for the picture at another size, where the server offers that.
pub fn sized(url: &str, n: u32) -> String {
    // Spotify's album covers come in three sizes, told apart by this part of the address.
    const ALBUM: &str = "/image/ab67616d0000";
    if let Some(i) = url.find(ALBUM).map(|i| i + ALBUM.len())
        && (url.contains(".scdn.co/") || url.contains(".spotifycdn.com/"))
        && url.is_char_boundary(i + 4)
    {
        return format!("{}{}{}", &url[..i], if n > 300 { "b273" } else { "1e02" }, &url[i + 4..]);
    }
    match url.rfind("=w") {
        Some(i) if url.contains("googleusercontent.com") => format!("{}=w{n}-h{n}-l90-rj", &url[..i]),
        _ => url.to_string(),
    }
}

/// Small covers, fetched in the background and forgotten when not drawn for a while.
pub struct Thumbs {
    kept: HashMap<String, (ID2D1Bitmap1, u64)>,
    asked: HashSet<String>,
    jobs: mpsc::Sender<String>,
    done: Arc<Mutex<Vec<(String, Option<Cover>)>>>,
    now: u64,
}

impl Thumbs {
    pub fn new() -> Thumbs {
        let (jobs, rx) = mpsc::channel::<String>();
        let (rx, done) = (Arc::new(Mutex::new(rx)), Arc::new(Mutex::new(Vec::new())));
        for _ in 0..2 {
            let (rx, done) = (rx.clone(), done.clone());
            std::thread::spawn(move || {
                media::com_init();
                let agent = lyrics::agent();
                loop {
                    let Ok(url) = rx.lock().unwrap().recv() else { return };
                    let cover = agent
                        .get(sized(&url, THUMB))
                        .call()
                        .and_then(|mut r| r.body_mut().read_to_vec())
                        .ok()
                        .and_then(|b| media::decode_to(&b, THUMB * 2).ok())
                        .map(square);
                    done.lock().unwrap().push((url, cover));
                }
            });
        }
        Thumbs { kept: HashMap::new(), asked: HashSet::new(), jobs, done, now: 0 }
    }
    /// Takes in what has arrived. Returns whether there is anything new to draw.
    pub fn arrive(&mut self, p: &Painter) -> bool {
        let done = std::mem::take(&mut *self.done.lock().unwrap());
        let mut new = false;
        for (url, cover) in done {
            // One that failed stays in `asked`, so it is not tried over and over.
            if let Some(b) = cover.and_then(|c| p.image(c.w, c.h, &c.bgra).ok()) {
                self.asked.remove(&url);
                self.kept.insert(url, (b, self.now));
                new = true;
            }
        }
        while self.kept.len() > THUMBS {
            let Some(old) = self.kept.iter().min_by_key(|e| e.1.1).map(|e| e.0.clone()) else { break };
            self.kept.remove(&old);
        }
        new
    }
    /// Pictures belong to the graphics device and die with it.
    pub fn clear(&mut self) {
        self.kept.clear();
        self.asked.clear();
    }
    fn get(&mut self, url: &str) -> Option<ID2D1Bitmap1> {
        if let Some(e) = self.kept.get_mut(url) {
            e.1 = self.now;
            return Some(e.0.clone());
        }
        if url.starts_with("https://") && self.asked.insert(url.into()) {
            let _ = self.jobs.send(url.into());
        }
        None
    }
}

/// The middle square, as video pictures are wide.
fn square(c: Cover) -> Cover {
    let n = c.w.min(c.h);
    if c.w == c.h {
        return c;
    }
    let (x, y) = (((c.w - n) / 2) as usize, ((c.h - n) / 2) as usize);
    let (w, n4) = (c.w as usize * 4, n as usize * 4);
    let bgra = (y..y + n as usize).flat_map(|r| &c.bgra[r * w + x * 4..r * w + x * 4 + n4]).copied().collect();
    Cover { w: n, h: n, bgra }
}

// ---- drawing ----

#[derive(Default)]
pub struct Library {
    pub input: Input,
    pub motion: Motion,
    pub design: Design,
    shift: Shift,
    /// The menu of a song, while it is open.
    menu: Option<Menu>,
    /// When the current song has sung lines, in seconds. The rest of its progress bar is quieter.
    pub sung: Vec<(f32, f32)>,
    /// The place last shown as chosen at the top.
    tab: usize,
    /// Where the pointer was last, for the light on the glass.
    lamp: (f32, f32),
    drag: Option<&'static str>,
    /// Whether typing goes to the search box.
    typing: bool,
    query: Vec<char>,
    caret: usize,
    /// Everything in the box is selected.
    all: bool,
    /// First half of a character that needs two.
    half: u16,
    /// Where the progress knob is being dragged to.
    seek: Option<f32>,
    /// Height of the page, measured by the previous frame.
    full: f32,
}

/// The sung parts of a song, short pauses included.
pub fn sung(lines: &[lyrics::Line]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    for l in lines {
        match out.last_mut() {
            Some(last) if l.start - last.1 < 5.0 => last.1 = last.1.max(l.end),
            _ => out.push((l.start, l.end)),
        }
    }
    out
}

impl Ui<'_> {
    fn icon(&mut self, s: &str, x: f32, y: f32, size: f32, c: Rgb) {
        let k = self.k;
        self.p.text(s, ICONS, x * k, (y - size * 0.52) * k, size * k, 400, Align::Center, c, self.a);
    }
    /// Text that ends in … where it would not fit.
    #[allow(clippy::too_many_arguments)]
    pub fn short(&mut self, s: &str, x: f32, y: f32, w: f32, size: f32, weight: i32, c: Rgb) {
        let k = self.k;
        if self.p.text_width(s, UI, size * k, weight) <= w * k {
            return self.text(s, x, y, size, weight, Align::Left, c);
        }
        let chars: Vec<char> = s.chars().collect();
        let cut = |n: usize| chars[..n].iter().collect::<String>().trim_end().to_string() + "…";
        let (mut lo, mut hi) = (0, chars.len());
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if self.p.text_width(&cut(mid), UI, size * k, weight) <= w * k { lo = mid } else { hi = mid }
        }
        self.text(&cut(lo), x, y, size, weight, Align::Left, c);
    }
    #[allow(clippy::too_many_arguments)]
    fn cover(&mut self, thumbs: &mut Thumbs, url: &str, x: f32, y: f32, size: f32, radius: f32) {
        let look = self.look;
        let k = self.k;
        match thumbs.get(url) {
            Some(b) => self.p.draw_rounded(&b, rect(x * k, y * k, size * k, size * k), radius * k, self.a),
            None => self.fill(x, y, size, size, radius, look.line),
        }
    }
    /// A round button with an icon.
    fn round(&mut self, icon: &str, x: f32, y: f32, r: f32, size: f32, on: bool) -> bool {
        self.switch(icon, x, y, r, size, on, false)
    }
    /// The same for something that can be on, which `lit` says.
    #[allow(clippy::too_many_arguments)]
    fn switch(&mut self, icon: &str, x: f32, y: f32, r: f32, size: f32, on: bool, lit: bool) -> bool {
        let look = self.look;
        let over = on && (self.input.x - x).hypot(self.input.y - y) < r;
        let id = key(("round", icon));
        let hover = self.hover(id, over);
        let s = self.press(id, over, 0.1);
        self.grow(x - r, y - r, r * 2.0, r * 2.0, s);
        self.faded(hover, |ui| ui.circle(x, y, r, if look.you { look.high } else { look.line }));
        self.icon(icon, x, y, size, if lit { look.accent } else if on { look.text } else { look.muted.mix(look.bg, 0.5) });
        if lit {
            self.circle(x, y + r * 0.76, 1.6, look.accent);
        }
        self.p.reset();
        over && self.input.press
    }
    /// Part number `n` of a page that is coming in: its opacity and how far below its place it still is.
    fn entering(&mut self, page: u64, n: usize) -> (f32, f32) {
        let t = self.mo.age(key((page, "in"))) - n.min(10) as f32 * 0.028;
        let a = ease_out(t / 0.28);
        (a, 10.0 * (1.0 - a))
    }
}

impl Library {
    /// `w` and `h` are the visible size in logical pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self, p: &mut Painter, k: f32, w: f32, h: f32, pal: Palette, m: &mut Player, thumbs: &mut Thumbs, signing: bool,
    ) -> Option<Ask> {
        let mut ask = None;
        thumbs.now += 1;
        m.settle();
        let asked = std::mem::take(&mut self.input.menu);
        if asked || signing {
            self.menu = None;
        }
        // While the menu is open, nothing below it can be pointed at.
        let kept = (self.input.x, self.input.press, self.input.wheel);
        let open = self.menu.is_some();
        if open {
            (self.input.x, self.input.press, self.input.wheel) = (-1.0, false, 0.0);
        }
        self.motion.begin();
        let look = self.shift.look(&mut self.motion, self.design, pal);
        p.fill(rect(0.0, 0.0, w * k, h * k), 0.0, look.bg, 1.0);
        lamp(p, &mut self.motion, &mut self.lamp, &self.input, w, h, k);
        if !self.input.down {
            if self.drag.take() == Some("progress")
                && let Some(to) = self.seek.take()
            {
                m.seek(to);
            }
            self.seek = None;
        }
        if signing {
            let mut ui = Ui { p, k, pal, look, input: &self.input, drag: &mut self.drag, mo: &mut self.motion, a: 1.0 };
            ui.short("Sign in to see your libraries. Music is paused meanwhile.", EDGE, 15.0, w - 190.0, 13.5, 400, look.muted);
            return ui.button(w - 142.0, 7.0, 124.0, "Back to music", false).then_some(Ask::CancelSignIn);
        }

        let wheel = std::mem::take(&mut self.input.wheel);
        let view = (h - TOP - BOTTOM).max(1.0);
        let hidden = (self.full - view).max(0.0);
        let bar = (view * view / self.full.max(1.0)).max(36.0);
        if hidden > 0.0 && self.input.press && self.input.x > w - 14.0 && (TOP..h - BOTTOM).contains(&self.input.y) {
            self.drag = Some("scroll");
        }
        let page = m.page_mut();
        page.scroll -= wheel;
        if self.drag == Some("scroll") {
            page.scroll = (self.input.y - TOP - bar / 2.0) / (view - bar).max(1.0) * hidden;
        }
        // Until something has been drawn there is no height to go by.
        if self.full > 0.0 {
            page.scroll = page.scroll.clamp(0.0, hidden);
        }
        let depth = m.pages.len();
        let page = m.page();
        let id = key((depth, format!("{:?}", page.kind), page.load == Load::Done));
        let scroll = self.motion.to(key((id, "scroll")), page.scroll, Feel::Glide);

        // Only what is inside the page area can be pointed at there.
        let inside = (TOP..h - BOTTOM).contains(&self.input.y) && self.input.x < w - 14.0 && self.drag.is_none();
        // A slider of the page follows the pointer everywhere, and nothing else is under it then.
        let sliding = matches!(self.drag, Some("Hours" | "Minutes"));
        let input = Input { x: if inside || sliding { self.input.x } else { -1.0 }, y: if sliding { -1e6 } else { self.input.y }, press: self.input.press || asked, menu: asked, down: self.input.down, ..Input::default() };
        let mut ui = Ui { p, k, pal, look, input: &input, drag: &mut self.drag, mo: &mut self.motion, a: 1.0 };
        // The page runs on under the floating bars. The flat ones have the space to themselves.
        if look.flat {
            ui.p.clip(rect(0.0, TOP * k, w * k, view * k));
        }
        let (end, mut todo) = content(&mut ui, m, thumbs, id, w, h, TOP - scroll + 4.0);
        let (mut chosen, mut queued) = (None, None);
        if asked {
            chosen = match todo.take() {
                Some(Todo::Song(i)) => Some(i),
                Some(Todo::List(l, n)) => l.into_iter().nth(n),
                Some(Todo::Queued(n)) => {
                    queued = Some(n);
                    m.queue.get(n).cloned()
                }
                _ => None,
            };
        }
        let shades: &[(f32, f32, f32, f32)] = if look.flat {
            ui.p.unclip();
            &[]
        } else {
            &[(0.0, TOP + 8.0, 0.9, 0.0), (h - BOTTOM - 16.0, BOTTOM + 16.0, 0.0, 0.85)]
        };
        for &(y, height, a, b) in shades {
            ui.p.fill_gradient(rect(0.0, y * k, w * k, height * k), (0.0, y * k), (0.0, (y + height) * k), &[(0.0, look.bg, a), (1.0, look.bg, b)]);
        }
        if !look.you && !look.flat {
            ui.p.behind(rect(0.0, 0.0, w * k, h * k));
        }
        self.full = end + scroll - TOP + 20.0;

        let mut ui = Ui { p, k, pal, look, input: &self.input, drag: &mut self.drag, mo: &mut self.motion, a: 1.0 };
        if hidden > 0.0 {
            let near = *ui.drag == Some("scroll") || ui.over(w - 14.0, TOP, 14.0, view);
            let lit = ui.hover(key("scrollbar"), near);
            ui.fill(w - 9.0, TOP + scroll / hidden * (view - bar) + 3.0, 5.0, bar - 6.0, 2.5, look.line.mix(look.muted, lit));
        }

        // ---- top: places, search, account ----
        let mut x = EDGE;
        let deep = m.pages.len() > 1;
        if !look.flat {
            ui.glass(x - 12.0, 12.0, 36.0, 36.0, 18.0, 0.35);
        }
        if ui.round("\u{E72B}", x + 6.0, 30.0, 16.0, 14.0, deep) {
            m.back();
        }
        x += 34.0;
        const TABS: [&str; 3] = ["Home", "Library", "Queue"];
        let kinds = [Kind::Home, Kind::Library, Kind::Queue];
        let widths = TABS.map(|name| ui.p.text_width(name, UI, 14.0 * k, 600) / k + 24.0);
        let on = kinds.iter().position(|kind| m.page().kind == *kind);
        self.tab = on.unwrap_or(self.tab);
        // One marker slides from place to place, and fades on pages that are none of them.
        let places: Vec<_> = (0..3).map(|n| (x + widths[..n].iter().map(|w| w + 4.0).sum::<f32>(), widths[n])).collect();
        if !look.flat {
            ui.glass(x - 4.0, 11.0, widths.iter().sum::<f32>() + 16.0, 38.0, 19.0, 0.35);
        }
        let (dy, dh) = if look.flat { (13.0, 34.0) } else { (15.0, 30.0) };
        let shown = ui.mo.to(key("tab shown"), on.is_some() as u8 as f32, Feel::Fade);
        let mut under = vec![0.0; 3];
        ui.faded(shown, |ui| under = ui.drop("tab", &places, self.tab, dy, dh));
        for (n, kind) in kinds.into_iter().enumerate() {
            let tw = widths[n];
            let over = ui.over(x, 12.0, tw, 36.0);
            let lit = ui.hover(key(("tab", n)), over || on == Some(n));
            ui.text(TABS[n], x + tw / 2.0, 20.5, 14.0, 600, Align::Center, look.muted.mix(look.text, lit).mix(look.on_pick, under[n]));
            if ui.clicked(x, 12.0, tw, 36.0) && (on != Some(n) || m.page().load != Load::Waiting) {
                todo = Some(Todo::Open(kind));
            }
            x += tw + 4.0;
        }
        let account = if m.signed_in { "Sign out" } else { "Sign in" };
        if ui.button(w - EDGE - 84.0, 13.0, 84.0, account, false) {
            if m.ready || m.asleep {
                ask = Some(if m.signed_in { Ask::SignOut } else { Ask::SignIn });
            }
        }
        let (bx, bw) = (x + 8.0, (w - EDGE - 84.0 - 12.0 - x - 8.0).max(80.0));
        if ui.input.press {
            let inside = ui.over(bx, 13.0, bw, 34.0);
            // The first click selects the old search, so typing replaces it.
            self.all = inside && !self.typing && !self.query.is_empty();
            self.typing = inside;
            if inside {
                self.caret = self.query.len();
            }
        }
        let over = ui.over(bx, 13.0, bw, 34.0);
        let hover = ui.hover(key("search"), over);
        let lit = ui.mo.to(key("typing"), self.typing as u8 as f32, Feel::Fade);
        if look.flat {
            ui.fill(bx, 13.0, bw, 34.0, 8.0, look.card);
            ui.stroke(bx, 13.0, bw, 34.0, 8.0, 1.0, look.line.mix(look.muted, hover * 0.5).mix(look.accent, lit));
        } else {
            ui.glass(bx, 12.0, bw, 36.0, 18.0, 0.35);
            ui.faded(hover * 0.05, |ui| ui.fill(bx, 12.0, bw, 36.0, 18.0, Rgb::WHITE));
            ui.faded(lit, |ui| ui.stroke(bx + 0.5, 12.5, bw - 1.0, 35.0, 17.5, 1.0, look.accent));
        }
        ui.icon("\u{E721}", bx + 18.0, 30.0, 13.0, look.muted);
        let (tx, tw) = (bx + 34.0, bw - 44.0);
        ui.p.clip(rect(tx * k, 13.0 * k, tw * k, 34.0 * k));
        if self.query.is_empty() && !self.typing {
            ui.short(&format!("Search {}", m.service.name()), tx, 21.0, tw, 13.5, 400, look.muted);
        } else {
            let text: String = self.query.iter().collect();
            let before: String = self.query[..self.caret].iter().collect();
            // A trailing space has no width of its own, so it is measured with something after it.
            let dot = ui.p.text_width(".", UI, 13.5 * k, 400);
            let mut width = |s: &str| (ui.p.text_width(&format!("{s}."), UI, 13.5 * k, 400) - dot) / k;
            let (at, full) = (width(&before), width(&text));
            let shift = (at - tw + 4.0).max(0.0);
            if self.all {
                ui.fill(tx - shift, 20.0, full, 20.0, 2.0, if look.you { look.pick } else { pal.accent });
            }
            ui.text(&text, tx - shift, 21.0, 13.5, 400, Align::Left, look.text);
            if self.typing && !self.all {
                ui.fill(tx + at - shift, 21.0, 1.5, 18.0, 0.0, look.text);
            }
        }
        ui.p.unclip();

        // ---- bottom: what is playing ----
        let y = h - BOTTOM;
        if look.flat {
            ui.fill(0.0, y, w, BOTTOM, 0.0, look.raised);
            ui.fill(0.0, y, w, 1.0, 0.0, look.line);
        } else {
            ui.glass(8.0, y + 6.0, w - 16.0, 76.0, 22.0, 0.45);
        }
        let side = ((w - 300.0) / 2.0).clamp(120.0, 300.0);
        let song = m.song().cloned();
        if let Some(s) = &song {
            let a = ease_out(ui.mo.age(key(("song", &s.id))) / 0.28);
            let rise = 6.0 * (1.0 - a);
            ui.faded(a, |ui| {
                ui.cover(thumbs, &s.art, EDGE - 8.0, y + 16.0, 56.0, 8.0);
                let tx = EDGE + 60.0;
                let note = if m.note.is_empty() { &s.artist } else { &m.note };
                ui.short(&s.title, tx, y + 24.0 + rise, side - tx, 14.0, 600, look.text);
                ui.short(note, tx, y + 45.0 + rise, side - tx, 12.5, 400, if m.note.is_empty() { look.muted } else { look.accent });
            });
        } else if !m.note.is_empty() {
            ui.short(&m.note, EDGE, y + 34.0, side - EDGE, 12.5, 400, look.accent);
        }
        let on = song.is_some();
        let mid = w / 2.0;
        for (icon, dx, c) in [("\u{E892}", -48.0, Command::Previous), ("\u{E893}", 48.0, Command::Next)] {
            if ui.round(icon, mid + dx, y + 32.0, 17.0, 15.0, on) {
                m.command(c);
            }
        }
        if ui.switch("\u{E8B1}", mid - 90.0, y + 32.0, 16.0, 14.0, true, m.shuffle) {
            m.set_shuffle(!m.shuffle);
        }
        let again = if m.repeat == Repeat::One { "\u{E8ED}" } else { "\u{E8EE}" };
        if ui.switch(again, mid + 90.0, y + 32.0, 16.0, 14.0, true, m.repeat != Repeat::Off) {
            m.next_repeat();
        }
        let over = on && (ui.input.x - mid).hypot(ui.input.y - y - 32.0) < 20.0;
        if over && ui.input.press {
            m.command(Command::Toggle);
        }
        let hover = ui.hover(key("play"), over);
        let s = ui.press(key("play"), over, 0.08);
        if look.you {
            // Round while paused, squarer while playing or pressed.
            let square = ui.mo.to(key("play shape"), (on && m.playing) as u8 as f32, Feel::Snappy);
            let r = 20.0 - 7.0 * square.clamp(-0.1, 1.2) - 4.0 * ((1.0 - s) / 0.08).clamp(0.0, 1.0);
            ui.fill(mid - 25.0, y + 12.0, 50.0, 40.0, r.min(20.0), if on { look.main.mix(look.on_main, hover * 0.1) } else { look.line });
        } else {
            ui.grow(mid - 20.0, y + 12.0, 40.0, 40.0, s);
            ui.circle(mid, y + 32.0, 20.0, if on { look.text.mix(Rgb::WHITE, hover) } else { look.line });
        }
        let new = ease_out(ui.mo.age(key(("play", m.playing))) / 0.22);
        ui.grow(mid - 20.0, y + 12.0, 40.0, 40.0, s * (0.7 + 0.3 * new));
        ui.faded(new, |ui| ui.icon(if m.playing { "\u{E769}" } else { "\u{E768}" }, mid, y + 32.0, 17.0, if on { look.on_main } else { look.muted }));
        ui.p.reset();
        let (px, pw) = (side + 48.0, (w - side * 2.0 - 96.0).max(40.0));
        let length = m.length();
        if on && length > 0.0 && ui.clicked(px - 6.0, y + 54.0, pw + 12.0, 24.0) {
            *ui.drag = Some("progress");
        }
        if *ui.drag == Some("progress") {
            self.seek = Some(((ui.input.x - px) / pw).clamp(0.0, 1.0) * length);
        }
        let at = self.seek.unwrap_or_else(|| m.position());
        let u = if length > 0.0 { (at / length).clamp(0.0, 1.0) } else { 0.0 };
        let near = on && (self.seek.is_some() || (ui.drag.is_none() && ui.over(px - 6.0, y + 54.0, pw + 12.0, 24.0)));
        let grown = ui.mo.to(key("progress"), near as u8 as f32, Feel::Snappy);
        let thick = 4.0 + 2.0 * grown;
        let (top, r) = (y + 66.0 - thick / 2.0, thick / 2.0);
        if look.you {
            let wave = ui.mo.to(key("wave"), (on && m.playing && self.seek.is_none()) as u8 as f32, Feel::Open);
            if on {
                ui.bar(px, y + 66.0, pw, u, 4.0, grown, wave);
            } else {
                ui.fill(px, top, pw, thick, r, look.line);
            }
        } else {
            ui.fill(px, top, pw, thick, r, look.line);
        }
        if on && !look.you {
            // Where nobody sings, the bar is quieter.
            let sung = if length > 0.0 { self.sung.as_slice() } else { &[] };
            let to = |t: f32| px + pw * (t / length).clamp(0.0, 1.0);
            for &(from, end) in sung {
                ui.fill(to(from), top, to(end) - to(from), thick, r, look.line.mix(look.text, 0.22));
            }
            ui.faded(if sung.is_empty() { 1.0 } else { 0.5 }, |ui| ui.fill(px, top, pw * u, thick, r, look.accent));
            for &(from, end) in sung.iter().filter(|s| s.0 < at) {
                ui.fill(to(from), top, to(end.min(at)) - to(from), thick, r, look.accent);
            }
            ui.faded(grown.clamp(0.0, 1.0), |ui| ui.knob(px + pw * u, y + 66.0, grown, look.accent));
        }
        if on {
            ui.text(&clock(at), px - 10.0, y + 58.0, 12.0, 400, Align::Right, look.muted);
            ui.text(&clock(length), px + pw + 10.0, y + 58.0, 12.0, 400, Align::Left, look.muted);
        }
        let vw = 90.0_f32.min(side - 90.0);
        let vx = w - EDGE - vw;
        if ui.round(if m.volume > 0.0 { "\u{E767}" } else { "\u{E74F}" }, vx - 21.0, y + 44.0, 14.0, 15.0, true) {
            m.mute();
        }
        if ui.clicked(vx - 6.0, y + 32.0, vw + 12.0, 24.0) {
            *ui.drag = Some("volume");
        }
        if *ui.drag == Some("volume") {
            let to = ((ui.input.x - vx) / vw).clamp(0.0, 1.0);
            if to != m.volume {
                m.set_volume(to);
            }
        }
        let held = *ui.drag == Some("volume");
        let near = held || (ui.drag.is_none() && ui.over(vx - 6.0, y + 32.0, vw + 12.0, 24.0));
        let grown = ui.mo.to(key("volume"), near as u8 as f32, Feel::Snappy);
        if look.you {
            ui.bar(vx, y + 44.0, vw, m.volume, 5.0, grown, 0.0);
        } else {
            ui.fill(vx, y + 42.0, vw, 4.0, 2.0, look.line);
            ui.fill(vx, y + 42.0, vw * m.volume, 4.0, 2.0, look.muted.mix(look.text, grown.clamp(0.0, 1.0)));
            ui.knob(vx + vw * m.volume, y + 44.0, grown, look.muted.mix(look.text, grown.clamp(0.0, 1.0)));
        }

        match todo {
            Some(Todo::Song(i)) => m.play_song(i),
            Some(Todo::List(l, n)) => m.play_list(&l, n),
            Some(Todo::All(l)) => m.play_all(&l),
            Some(Todo::Shuffled(l)) => {
                // What plays now needs no shuffling on its way out.
                m.shuffle = true;
                m.play_all(&l);
            }
            Some(Todo::Stop) => m.next_stop(),
            Some(Todo::StopAfter(minutes)) => m.stop_after(minutes),
            Some(Todo::Queued(n)) => m.play_queued(n),
            Some(Todo::Open(kind)) => m.open(kind),
            Some(Todo::Shelf(n)) => m.open_shelf(n),
            Some(Todo::Retry) => m.fetch(),
            None => {}
        }
        if asked && self.input.y > y && (EDGE - 8.0..side).contains(&self.input.x) {
            chosen = song;
        }
        if open {
            (self.input.x, self.input.press) = (kept.0, kept.1);
        } else if let Some(s) = chosen {
            let mut menu = Menu::new(s, self.input.x, self.input.y);
            menu.queued = queued;
            self.menu = Some(menu);
        }
        if let Some(menu) = &mut self.menu {
            menu.scroll -= if open { kept.2 } else { 0.0 };
            let mut ui = Ui { p, k, pal, look, input: &self.input, drag: &mut self.drag, mo: &mut self.motion, a: 1.0 };
            if !song_menu(&mut ui, menu, m, w, h, open) {
                self.menu = None;
            }
        }
        ask
    }

    // ---- keyboard ----

    /// A UTF-16 unit from WM_CHAR, control characters included.
    pub fn char(&mut self, unit: u16, m: &mut Player) {
        if self.menu.take().is_some() && unit == 0x1B {
            return;
        }
        if !self.typing {
            match unit {
                0x20 => m.command(Command::Toggle),
                0x53 | 0x73 => m.set_shuffle(!m.shuffle), // S
                0x52 | 0x72 => m.next_repeat(),           // R
                0x4D | 0x6D => m.mute(),                  // M
                0x06 | 0x2F => (self.typing, self.all, self.caret) = (true, !self.query.is_empty(), self.query.len()), // Ctrl+F, /
                _ => {}
            }
            return;
        }
        match unit {
            0x08 if self.all => self.replace(""),
            0x08 if self.caret > 0 => {
                self.caret -= 1;
                self.query.remove(self.caret);
            }
            0x0D => {
                let q: String = self.query.iter().collect();
                if !q.trim().is_empty() {
                    m.open(Kind::Search(q.trim().into()));
                    self.typing = false;
                }
            }
            0x1B => self.typing = false,
            0x01 => (self.all, self.caret) = (!self.query.is_empty(), self.query.len()),
            0x16 => {
                let text = clipboard().unwrap_or_default();
                self.replace(&text);
            }
            0xD800..=0xDBFF => self.half = unit,
            0xDC00..=0xDFFF => {
                let pair = [std::mem::take(&mut self.half), unit];
                if let Ok(s) = String::from_utf16(&pair) {
                    self.replace(&s);
                }
            }
            0x20.. if unit != 0x7F => self.replace(&String::from_utf16_lossy(&[unit])),
            _ => {}
        }
    }
    fn replace(&mut self, with: &str) {
        if std::mem::take(&mut self.all) {
            self.query.clear();
            self.caret = 0;
        }
        for c in with.chars().filter(|c| !c.is_control()) {
            if self.query.len() < 200 {
                self.query.insert(self.caret, c);
                self.caret += 1;
            }
        }
    }
    /// Keys that make no character.
    pub fn key(&mut self, key: u16, m: &mut Player) {
        let key = VIRTUAL_KEY(key);
        if !self.typing {
            let by = match key {
                VK_UP => -60.0,
                VK_DOWN => 60.0,
                VK_PRIOR => -400.0,
                VK_NEXT => 400.0,
                VK_HOME => -1e6,
                VK_END => 1e6,
                _ => 0.0,
            };
            self.input.wheel -= by;
            match key {
                VK_BROWSER_BACK => m.back(),
                VK_LEFT => m.seek_by(-5.0),
                VK_RIGHT => m.seek_by(5.0),
                _ => {}
            }
            return;
        }
        match key {
            VK_LEFT => self.caret = if self.all { 0 } else { self.caret.saturating_sub(1) },
            VK_RIGHT => self.caret = (self.caret + 1).min(self.query.len()),
            VK_HOME => self.caret = 0,
            VK_END => self.caret = self.query.len(),
            VK_DELETE if self.all => return self.replace(""),
            VK_DELETE if self.caret < self.query.len() => {
                self.query.remove(self.caret);
            }
            _ => return,
        }
        self.all = false;
    }
}

fn clipboard() -> Option<String> {
    const TEXT: u32 = 13; // CF_UNICODETEXT
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(TEXT).ok().and_then(|h| {
            let h = windows::Win32::Foundation::HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            let s = windows::core::PCWSTR(p).to_string().ok();
            let _ = GlobalUnlock(h);
            s
        });
        let _ = CloseClipboard();
        text
    }
}

/// Draws the menu of a song and does what is clicked in it. Says whether it stays open.
fn song_menu(ui: &mut Ui, menu: &mut Menu, m: &mut Player, w: f32, h: f32, ready: bool) -> bool {
    let look = ui.look;
    let rows = menu.rows(m);
    let whole = rows.len() as f32 * MENU_ROW;
    let view = whole.min((h - 24.0 - MENU_HEAD - 8.0).clamp(MENU_ROW, MENU_ROW * 8.5));
    menu.scroll = menu.scroll.clamp(0.0, whole - view);
    let height = MENU_HEAD + view + 8.0;
    let x = menu.x.min(w - MENU_W - 12.0).max(12.0);
    let y = menu.y.min(h - height - 12.0).max(12.0);
    let mut act = None;
    ui.fill(x, y, MENU_W, height, 14.0, look.raised);
    ui.stroke(x, y, MENU_W, height, 14.0, 1.0, look.line);
    ui.short(&menu.song.title, x + 16.0, y + 11.0, MENU_W - 32.0, 14.0, 600, look.text);
    ui.short(&menu.song.artist, x + 16.0, y + 31.0, MENU_W - 32.0, 12.5, 400, look.muted);
    ui.fill(x + 1.0, y + MENU_HEAD - 5.0, MENU_W - 2.0, 1.0, 0.0, look.line);
    let (top, k) = (y + MENU_HEAD, ui.k);
    ui.p.clip(rect(x * k, top * k, (x + MENU_W) * k - x * k, view * k));
    let within = ui.input.y >= top && ui.input.y < top + view;
    for (n, (name, does)) in rows.into_iter().enumerate() {
        let ry = top + n as f32 * MENU_ROW - menu.scroll;
        if ry + MENU_ROW < top || ry > top + view {
            continue;
        }
        let over = does.is_some() && within && ui.over(x + 6.0, ry, MENU_W - 12.0, MENU_ROW);
        let lit = ui.hover(key(("menu", n)), over);
        if lit > 0.0 {
            ui.fill(x + 6.0, ry + 1.0, MENU_W - 12.0, MENU_ROW - 2.0, 9.0, look.raised.mix(look.line, lit));
        }
        ui.short(&name, x + 16.0, ry + 9.0, MENU_W - 32.0, 13.5, 400, if does.is_some() { look.text } else { look.muted });
        if over && ready && ui.input.press {
            act = does;
        }
    }
    ui.p.unclip();
    match act {
        Some(a) => menu.act(a, m),
        None => !(ready && ui.input.press && !ui.over(x, y, MENU_W, height)),
    }
}

/// Draws the current page from `y` down. Returns where it ends and what was clicked.
#[allow(clippy::too_many_arguments)]
fn content(ui: &mut Ui, m: &Player, thumbs: &mut Thumbs, id: u64, w: f32, h: f32, mut y: f32) -> (f32, Option<Todo>) {
    let look = ui.look;
    let page = m.page();
    let inner = w - EDGE * 2.0;
    let mut todo = None;
    // Parts come in one after another, counted as they are drawn.
    let mut nth = 0;
    let playing = m.song().map_or("", |s| &s.id);
    let visible = |y: f32, height: f32| y < h && y + height > 0.0;

    if page.kind == Kind::Queue {
        ui.text("Queue", EDGE, y, 22.0, 600, Align::Left, look.text);
        if ui.button(w - EDGE - 190.0, y, 190.0, &format!("Sleep timer: {}", m.stop_name()), m.stop.is_some()) && !ui.input.menu {
            todo = Some(Todo::Stop);
        }
        y += 42.0;
        if let Some((hours, minutes)) = m.stop_time() {
            let (wide, mut a, mut b) = ((inner - 32.0) / 2.0, hours as f32, minutes as f32);
            let moved = ui.slider(EDGE, y, wide, "Hours", &format!("{hours} h"), &mut a, 0.0, 24.0);
            if ui.slider(EDGE + wide + 32.0, y, wide, "Minutes", &format!("{minutes} min"), &mut b, 0.0, 59.0) || moved {
                let to = (a.round() as u32 * 60 + b.round() as u32).clamp(1, LONGEST);
                if to != m.minutes {
                    todo = Some(Todo::StopAfter(to));
                }
            }
            y += 56.0;
        }
        if m.queue.is_empty() {
            ui.text("Songs you play line up here", EDGE, y, 13.5, 400, Align::Left, look.muted);
        }
        for (n, i) in m.queue.iter().enumerate() {
            if visible(y, ROW) && { nth += 1; song_row(ui, thumbs, i, y, w, n == m.at, (id, n, nth)) } {
                todo = Some(Todo::Queued(n));
            }
            y += ROW;
        }
        return (y, todo);
    }
    match &page.load {
        Load::Waiting => {
            if !m.ready && !m.asleep {
                let what = format!("Starting {}…", m.service.name());
                ui.text(&what, w / 2.0, TOP + 80.0, 14.0, 400, Align::Center, look.muted);
                return (y, None);
            }
            // The shape of what is coming, not shown for pages that arrive at once.
            let a = ease_out((ui.mo.age(key((id, "wait"))) - 0.2) / 0.3);
            for n in 0..6 {
                ui.faded(a * (1.0 - n as f32 * 0.15), |ui| {
                    let y = y + n as f32 * ROW;
                    ui.fill(EDGE, y + 6.0, 40.0, 40.0, 6.0, look.raised);
                    ui.fill(EDGE + 52.0, y + 11.0, inner * [0.34, 0.27, 0.4][n % 3], 12.0, 4.0, look.raised);
                    ui.fill(EDGE + 52.0, y + 31.0, inner * [0.18, 0.22, 0.15][n % 3], 10.0, 4.0, look.raised);
                });
            }
            return (y, None);
        }
        Load::Failed(why) => {
            ui.text(why, w / 2.0, TOP + 80.0, 14.0, 400, Align::Center, look.text);
            if ui.button(w / 2.0 - 60.0, TOP + 112.0, 120.0, "Try again", true) {
                todo = Some(Todo::Retry);
            }
            return (y, todo);
        }
        Load::Done => {}
    }
    let songs = |s: &Shelf| s.items.iter().all(|i| !i.id.is_empty());

    if !page.title.is_empty() {
        let mut x = EDGE;
        let (a, dy) = ui.entering(id, 0);
        let art = !page.art.is_empty();
        let ty = y + if art { 20.0 } else { 0.0 };
        ui.faded(a, |ui| {
            if art {
                ui.cover(thumbs, &page.art, EDGE, y + dy, 144.0, 14.0);
                x += 168.0;
            }
            ui.short(&page.title, x, ty + dy, w - EDGE - x, 26.0, 600, look.text);
            ui.short(&page.artist, x, ty + 38.0 + dy, w - EDGE - x, 13.5, 400, look.muted);
        });
        nth += 1;
        let first = page.shelves.iter().find(|s| songs(s) && !s.items.is_empty());
        if let Some(s) = first {
            let mut hit = false;
            let mut mixed = false;
            ui.faded(a, |ui| {
                hit = ui.button(x, ty + 68.0, 96.0, "Play", true);
                mixed = ui.button(x + 106.0, ty + 68.0, 96.0, "Shuffle", false);
            });
            // The right button is for the songs, not for Play.
            if hit && !ui.input.menu {
                todo = Some(Todo::All(s.items.clone()));
            } else if mixed && !ui.input.menu {
                todo = Some(Todo::Shuffled(s.items.clone()));
            }
        }
        y += if art { 168.0 } else if first.is_some() { 124.0 } else { 48.0 };
    }
    if page.shelves.is_empty() {
        let text = match page.kind {
            Kind::Search(_) => "Nothing found",
            Kind::Library if !m.signed_in => "Sign in to see your libraries here",
            _ => "Nothing here",
        };
        ui.text(text, w / 2.0, TOP + 80.0, 14.0, 400, Align::Center, look.muted);
    }
    // Found songs are followed by similar ones, not by the other results.
    let from = m.pages.iter().rev().find(|p| p.kind != Kind::Shelf);
    let found = from.is_some_and(|p| matches!(p.kind, Kind::Search(_)));
    let fits = (((inner + GAP) / (CARD_W + GAP)) as usize).max(1);
    // Cards share the whole width, so the last one ends where the rows do.
    let cw = (inner - GAP * (fits - 1) as f32) / fits as f32;
    let ch = cw + CARD_TEXT;
    for (n, shelf) in page.shelves.iter().enumerate() {
        let rows = songs(shelf) && page.kind != Kind::Home;
        // Pages of many shelves show one line of each.
        let line = !rows && (page.shelves.len() > 1 || page.kind == Kind::Home);
        // A search shows its best songs, so the playlists below them are in sight.
        let short = rows && page.shelves.len() > 1 && matches!(page.kind, Kind::Search(_));
        let most = if short { BEST_SONGS } else if line { fits } else { usize::MAX };
        let shown = most.min(shelf.items.len());
        if !shelf.title.is_empty() {
            let (a, dy) = ui.entering(id, nth);
            ui.faded(a, |ui| ui.short(&shelf.title, EDGE, y + 6.0 + dy, inner - 90.0, 17.0, 600, look.text));
            if shelf.items.len() > shown {
                let over = ui.over(w - EDGE - 70.0, y, 70.0, 30.0);
                let hover = ui.hover(key((id, n, "all")), over);
                ui.faded(a, |ui| ui.text("Show all", w - EDGE, y + 9.0 + dy, 13.0, 600, Align::Right, look.muted.mix(look.text, hover)));
                if ui.clicked(w - EDGE - 70.0, y, 70.0, 30.0) {
                    todo = Some(Todo::Shelf(n));
                }
            }
            y += 40.0;
        }
        if rows {
            for (c, i) in shelf.items[..shown].iter().enumerate() {
                if visible(y, ROW) && { nth += 1; song_row(ui, thumbs, i, y, w, i.id == playing, (id, n * 10_000 + c, nth)) } {
                    todo = Some(if found { Todo::Song(i.clone()) } else { Todo::List(shelf.items.clone(), c) });
                }
                y += ROW;
            }
            y += 18.0;
            continue;
        }
        for (c, i) in shelf.items[..shown].iter().enumerate() {
            let (x, y) = (EDGE + (c % fits) as f32 * (cw + GAP), y + (c / fits) as f32 * (ch + GAP));
            let now = !i.id.is_empty() && i.id == playing;
            if visible(y, ch) && { nth += 1; card(ui, thumbs, i, (x, y, cw), now, (id, n * 10_000 + c, nth)) } {
                todo = Some(if i.id.is_empty() { Todo::Open(Kind::List(i.list.clone())) } else { Todo::Song(i.clone()) });
            }
        }
        y += shown.div_ceil(fits) as f32 * (ch + GAP) + 6.0;
    }
    (y, todo)
}

/// `at` is the page, the place in it, and the turn in which it comes in.
fn song_row(ui: &mut Ui, thumbs: &mut Thumbs, i: &Item, y: f32, w: f32, now: bool, at: (u64, usize, usize)) -> bool {
    let look = ui.look;
    let (x, inner) = (EDGE - 8.0, w - EDGE * 2.0 + 16.0);
    let id = key((at.0, at.1, &i.id));
    let over = ui.over(x, y, inner, ROW - 2.0);
    let hover = ui.hover(id, over);
    let s = ui.press(id, over, 0.01);
    let lit = ui.mo.to(key((id, "now")), now as u8 as f32, Feel::Fade);
    let (a, dy) = ui.entering(at.0, at.2);
    let hit = ui.clicked(x, y, inner, ROW - 2.0);
    ui.grow(x, y, inner, ROW - 2.0, s);
    let y = y + dy;
    ui.faded(a, |ui| {
        ui.faded(lit.max(hover * 0.6), |ui| ui.fill(x, y, inner, ROW - 2.0, if look.you { 16.0 } else { 10.0 }, if look.you { look.high.mix(look.pick, lit) } else { look.line }));
        let nudge = 3.0 * hover;
        ui.cover(thumbs, &i.art, x + 6.0 + nudge, y + 6.0, 40.0, 6.0);
        ui.faded(hover, |ui| {
            ui.faded(0.55, |ui| ui.fill(x + 6.0 + nudge, y + 6.0, 40.0, 40.0, 6.0, Rgb::BLACK));
            ui.icon("\u{E768}", x + 26.0 + nudge, y + 26.0, 15.0, Rgb::WHITE);
        });
        let tx = x + 58.0 + nudge;
        let time = if i.duration > 0.0 { clock(i.duration) } else { String::new() };
        ui.text(&time, w - EDGE - 4.0, y + 17.0, 12.5, 400, Align::Right, look.muted);
        let room = w - EDGE - 60.0 - x - 58.0;
        // The album gets a column of its own where there is room.
        let wide = room > 460.0 && !i.album.is_empty();
        let tw = if wide { room * 0.6 } else { room };
        ui.short(&i.title, tx, y + 7.0, tw, 14.0, 600, look.text.mix(look.accent, lit));
        ui.short(&i.artist, tx, y + 27.0, tw, 12.5, 400, look.muted);
        if wide {
            ui.short(&i.album, x + 58.0 + room * 0.6 + 16.0, y + 17.0, room * 0.4 - 16.0, 12.5, 400, look.muted);
        }
    });
    ui.p.reset();
    hit
}

fn card(ui: &mut Ui, thumbs: &mut Thumbs, i: &Item, (x, y, size): (f32, f32, f32), now: bool, at: (u64, usize, usize)) -> bool {
    let look = ui.look;
    let id = key((at.0, at.1, &i.id, &i.list));
    let over = ui.over(x, y, size, size + CARD_TEXT);
    let hover = ui.hover(id, over);
    let lift = ui.mo.to(key((id, "lift")), over as u8 as f32, Feel::Snappy);
    let s = ui.press(id, over, 0.03);
    let (a, dy) = ui.entering(at.0, at.2);
    let hit = ui.clicked(x, y, size, size + CARD_TEXT);
    ui.grow(x, y, size, size, s);
    let y = y + dy;
    ui.faded(a, |ui| {
        let top = y - 4.0 * lift;
        ui.cover(thumbs, &i.art, x, top, size, 12.0);
        ui.faded(hover, |ui| {
            ui.faded(0.25, |ui| ui.fill(x, top, size, size, 12.0, Rgb::BLACK));
            // Only songs start at once. The others open a page.
            if !i.id.is_empty() {
                let (cx, cy) = (x + size - 28.0, top + size - 28.0);
                ui.circle(cx, cy, 13.0 + 5.0 * lift, look.main);
                ui.icon("\u{E768}", cx, cy, 15.0, look.on_main);
            }
        });
        ui.short(&i.title, x, y + size + 8.0, size, 13.5, 600, if now { look.accent } else { look.text });
        ui.short(&i.artist, x, y + size + 28.0, size, 12.5, 400, look.muted);
    });
    ui.p.reset();
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn type_in(l: &mut Library, m: &mut Player, s: &str) {
        s.encode_utf16().for_each(|u| l.char(u, m));
    }

    #[test]
    fn typing_a_search() {
        let mut m = Player::new(1.0);
        let mut l = Library { typing: true, ..Library::default() };
        type_in(&mut l, &mut m, "lauffy \u{1F319}");
        type_in(&mut l, &mut m, "\u{8}\u{8}\u{8}");
        l.key(VK_LEFT.0, &mut m);
        type_in(&mut l, &mut m, "\u{8}");
        l.key(VK_END.0, &mut m);
        type_in(&mut l, &mut m, "ey\r");
        assert_eq!(m.page().kind, Kind::Search("laufey".into()));
        assert!(!l.typing);
        // Starting again replaces the old search.
        type_in(&mut l, &mut m, "/new\r");
        assert_eq!(m.page().kind, Kind::Search("new".into()));
    }

    #[test]
    fn clicking_a_song_plays_it() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(900, 700).unwrap();
        let mut m = Player::new(1.0);
        let song = |id: &str| Item { id: id.into(), title: id.into(), duration: 100.0, ..Item::default() };
        let page = m.page_mut();
        page.kind = Kind::List("x".into());
        page.load = Load::Done;
        page.shelves = vec![Shelf { title: String::new(), items: vec![song("a"), song("b")] }];
        let (mut l, mut t) = (Library::default(), Thumbs::new());
        let mut click = |x: f32, y: f32, m: &mut Player| {
            (l.input.x, l.input.y, l.input.press, l.input.down) = (x, y, true, true);
            p.begin(&target);
            let ask = l.draw(&mut p, 1.0, 900.0, 700.0, Config::default().palette(), m, &mut t, false);
            p.end().unwrap();
            (l.input.press, l.input.down) = (false, false);
            ask
        };
        click(300.0, TOP + 4.0 + ROW * 1.5, &mut m);
        assert_eq!(m.song().unwrap().id, "b");
        assert_eq!(m.queue.len(), 2);
        // The player bar covers the page, so nothing beneath it can be hit.
        click(20.0, 690.0, &mut m);
        assert_eq!(m.at, 1);
        assert_eq!(click(850.0, 30.0, &mut m), None);
        m.ready = true;
        assert_eq!(click(850.0, 30.0, &mut m), Some(Ask::SignIn));
    }

    #[test]
    fn the_sleep_timer_is_set_with_sliders() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(900, 700).unwrap();
        let mut m = Player::new(1.0);
        let song = |n: usize| Item { id: format!("s{n}"), title: "Song".into(), duration: 100.0, ..Item::default() };
        m.play_list(&(0..5).map(song).collect::<Vec<_>>(), 0);
        m.page_mut().kind = Kind::Queue;
        let (mut l, mut t) = (Library::default(), Thumbs::new());
        let mut at = |x: f32, y: f32, press: bool, down: bool, m: &mut Player| {
            (l.input.x, l.input.y, l.input.press, l.input.down) = (x, y, press, down);
            p.begin(&target);
            l.draw(&mut p, 1.0, 900.0, 700.0, Config::default().palette(), m, &mut t, false);
            p.end().unwrap();
        };
        let (button, line) = (TOP + 20.0, TOP + 4.0 + 42.0 + 28.0);
        at(800.0, button, true, true, &mut m);
        assert_eq!(m.stop_time(), Some((0, 30)));
        at(800.0, button, false, false, &mut m);
        // The pointer may leave the line, and even the page, while it drags.
        let wide = (900.0 - EDGE * 2.0 - 32.0) / 2.0;
        at(EDGE + 5.0, line, true, true, &mut m);
        at(EDGE + wide * 7.0 / 24.0, line + 60.0, false, true, &mut m);
        assert_eq!(m.stop_time(), Some((7, 30)));
        at(EDGE + wide * 9.0 / 24.0, 5.0, false, true, &mut m);
        assert_eq!(m.stop_time(), Some((9, 30)));
        at(300.0, 300.0, false, false, &mut m);
        for minute in [17, 0, 59] {
            let x = EDGE + wide + 32.0 + wide * minute as f32 / 59.0;
            at(x, line, true, true, &mut m);
            at(x, line, false, false, &mut m);
            assert_eq!(m.stop_time(), Some((9, minute)));
        }
        at(EDGE + wide, line, true, true, &mut m);
        at(EDGE + wide, line, false, false, &mut m);
        assert_eq!((m.minutes, m.stop_name().as_str(), m.at), (LONGEST, "24 h", 0));
        at(800.0, button, true, true, &mut m);
        at(800.0, button, false, false, &mut m);
        assert_eq!((m.stop_name().as_str(), m.stop_time()), ("End of song", None));
    }

    #[test]
    fn a_search_shows_playlists_below_the_best_songs() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(900, 700).unwrap();
        let mut m = Player::new(1.0);
        let song = |n: usize| Item { id: format!("s{n}"), title: "Song".into(), ..Item::default() };
        let list = |n: usize| Item { list: format!("VL{n}"), title: "Mix".into(), ..Item::default() };
        let page = m.page_mut();
        page.kind = Kind::Search("x".into());
        page.load = Load::Done;
        page.shelves = vec![
            Shelf { title: "Songs".into(), items: (0..20).map(song).collect() },
            Shelf { title: "Libraries".into(), items: (0..20).map(list).collect() },
        ];
        let (mut l, mut t) = (Library::default(), Thumbs::new());
        let mut click = |x: f32, y: f32, m: &mut Player| {
            (l.input.x, l.input.y, l.input.press, l.input.down) = (x, y, true, true);
            p.begin(&target);
            l.draw(&mut p, 1.0, 900.0, 700.0, Config::default().palette(), m, &mut t, false);
            p.end().unwrap();
            (l.input.press, l.input.down) = (false, false);
        };
        let lists = TOP + 4.0 + 40.0 + ROW * BEST_SONGS as f32 + 18.0;
        click(EDGE + CARD_W + GAP + 20.0, lists + 40.0 + 60.0, &mut m);
        assert_eq!(m.page().kind, Kind::List("VL1".into()));
        m.back();
        // All songs, and one of them still brings similar songs instead of the other results.
        click(900.0 - EDGE - 20.0, TOP + 4.0 + 12.0, &mut m);
        assert_eq!((m.page().kind.clone(), m.page().shelves[0].items.len()), (Kind::Shelf, 20));
        m.pages.last_mut().unwrap().title.clear();
        click(300.0, TOP + 4.0 + ROW * 6.5, &mut m);
        assert_eq!((m.song().unwrap().id.as_str(), m.queue.len()), ("s6", 1));
    }

    #[test]
    fn the_right_button_opens_a_menu_for_a_song() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(900, 700).unwrap();
        let mut m = Player::new(1.0);
        let song = |n: usize| Item { id: format!("s{n}"), title: "Song".into(), artist: "Someone".into(), ..Item::default() };
        let page = m.page_mut();
        (page.kind, page.load) = (Kind::List("x".into()), Load::Done);
        page.shelves = vec![Shelf { title: String::new(), items: (0..30).map(song).collect() }];
        let (mut l, mut t) = (Library::default(), Thumbs::new());
        let mut click = |l: &mut Library, x: f32, y: f32, right: bool, m: &mut Player| {
            (l.input.x, l.input.y, l.input.press, l.input.menu) = (x, y, !right, right);
            p.begin(&target);
            l.draw(&mut p, 1.0, 900.0, 700.0, Config::default().palette(), m, &mut t, false);
            p.end().unwrap();
            (l.input.press, l.input.menu) = (false, false);
        };
        let second = TOP + 4.0 + ROW * 1.5;
        let line = |n: f32| second + MENU_HEAD + MENU_ROW * (n + 0.5);
        // It opens without playing the song, and a click beside it only closes it.
        click(&mut l, 300.0, second, true, &mut m);
        assert_eq!((l.menu.as_ref().unwrap().song.id.as_str(), m.queue.len()), ("s1", 0));
        click(&mut l, 100.0, second, false, &mut m);
        assert!(l.menu.is_none() && m.queue.is_empty());
        click(&mut l, 300.0, second, true, &mut m);
        l.char(0x1B, &mut m);
        assert!(l.menu.is_none());
        click(&mut l, 300.0, second, true, &mut m);
        click(&mut l, 320.0, line(0.0), false, &mut m);
        assert!(l.menu.is_none());
        assert_eq!(m.queue.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["s1"]);
        click(&mut l, 300.0, second, true, &mut m);
        click(&mut l, 320.0, line(4.0), false, &mut m);
        assert_eq!(m.page().kind, Kind::Artist("s1".into()));
    }

    #[test]
    fn instrumental_parts_are_gaps() {
        let line = |start, end| lyrics::Line { words: Default::default(), start, end, rtl: false };
        assert_eq!(sung(&[line(10.0, 12.0), line(14.0, 20.0), line(40.0, 44.0)]), [(10.0, 20.0), (40.0, 44.0)]);
        assert!(sung(&[]).is_empty());
    }

    #[test]
    fn a_page_comes_in_and_rests() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(900, 700).unwrap();
        let mut m = Player::new(1.0);
        let song = |n: usize| Item { id: format!("s{n}"), title: "Song".into(), ..Item::default() };
        let page = m.page_mut();
        (page.kind, page.load) = (Kind::List("x".into()), Load::Done);
        page.shelves = vec![Shelf { title: String::new(), items: (0..30).map(song).collect() }];
        let (mut l, mut t) = (Library::default(), Thumbs::new());
        l.motion.on = true;
        let mut frame = |l: &mut Library| {
            p.begin(&target);
            l.draw(&mut p, 1.0, 900.0, 700.0, Config::default().palette(), &mut m, &mut t, false);
            p.end().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
            l.motion.busy
        };
        assert!(frame(&mut l));
        assert!((0..150).any(|_| !frame(&mut l)));
        // Pointing at a song moves again, and settles again.
        (l.input.x, l.input.y) = (300.0, 200.0);
        frame(&mut l);
        assert!(frame(&mut l));
        assert!((0..150).any(|_| !frame(&mut l)));
    }

    #[test]
    fn pictures() {
        assert_eq!(sized("https://i.scdn.co/image/ab67616d0000485174c7", 160), "https://i.scdn.co/image/ab67616d00001e0274c7");
        assert_eq!(sized("https://i.scdn.co/image/ab67616d00001e0274c7", 1000), "https://i.scdn.co/image/ab67616d0000b27374c7");
        assert_eq!(sized("https://image-cdn-ak.spotifycdn.com/image/ab67616d0000485174c7", 1000), "https://image-cdn-ak.spotifycdn.com/image/ab67616d0000b27374c7");
        assert_eq!(sized("https://i.scdn.co/image/ab67616d0000", 160), "https://i.scdn.co/image/ab67616d0000");
        assert_eq!(sized("https://lh3.googleusercontent.com/ab=w60-h60-l90-rj", 160), "https://lh3.googleusercontent.com/ab=w160-h160-l90-rj");
        assert_eq!(sized("https://i.ytimg.com/vi/x/sd.jpg", 160), "https://i.ytimg.com/vi/x/sd.jpg");
        let c = square(Cover { w: 4, h: 2, bgra: (0..32).collect() });
        assert_eq!((c.w, c.h, c.bgra[0], c.bgra[8]), (2, 2, 4, 20));
    }

    #[test]
    fn random_clicks_and_keys_never_break_it() {
        let mut p = Painter::new().unwrap();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % below.max(1)
        };
        let names = ["", "Song", "مرحبا بالعالم", "夜に駆ける", "🌙🌙", "A very long name that goes on and on and does not fit anywhere at all, not even in the widest list there is"];
        for round in 0..12 {
            let (w, h) = [(900, 700), (420, 300), (1600, 900), (200, 120)][round % 4];
            let target = p.offscreen(w, h).unwrap();
            let service = if round % 3 == 0 { crate::config::Service::YouTubeMusic } else { crate::config::Service::Spotify };
            let mut m = Player::of(service, 1.0);
            m.fetch();
            let (mut l, mut t) = (Library::default(), Thumbs::new());
            for _ in 0..220 {
                match random(9) {
                    0 => m.receive(r#"{"type":"ready","signed_in":true}"#),
                    1 | 2 => {
                        for r in m.take_messages().into_iter().filter(|r| r["do"] == "get") {
                            let items: Vec<_> = (0..random(40)).map(|k| {
                                let name = names[random(names.len())];
                                if random(3) == 0 { serde_json::json!({"list": format!("/playlist/{k}"), "title": name, "artist": name}) } else { serde_json::json!({"id": format!("s{k}"), "title": name, "artist": name, "album": name, "by": "/artist/x", "duration": random(9000)}) }
                            }).collect();
                            let shelves: Vec<_> = (0..random(5)).map(|_| serde_json::json!({"title": names[random(names.len())], "items": items})).collect();
                            m.receive(&serde_json::json!({"type": "page", "n": r["n"], "page": {"title": "T", "shelves": shelves}}).to_string());
                        }
                    }
                    3 => l.char([8, 13, 27, 47, 97, 109, 114, 115, 0xD83C, 0xDF19, 32, 115, 114, 109, 0x645, 1, 22][random(11)], &mut m),
                    4 => l.key(8 + random(120) as u16, &mut m),
                    _ => {
                        let edge = [0.0, 30.0, h as f32 - 40.0][random(3)];
                        (l.input.x, l.input.y) = (random(w as usize) as f32, if random(2) == 0 { edge } else { random(h as usize) as f32 });
                        (l.input.press, l.input.down) = (random(2) == 0, random(2) == 0);
                        (l.input.menu, l.input.wheel) = (random(4) == 0, [0.0, 60.0, -400.0, 1e6][random(4)]);
                    }
                }
                p.begin(&target);
                l.draw(&mut p, 1.0, w as f32, h as f32, Config::default().palette(), &mut m, &mut t, random(2) == 0);
                p.end().unwrap();
                (l.input.press, l.input.menu, l.input.wheel) = (false, false, 0.0);
                assert!(m.queue.is_empty() || m.at < m.queue.len());
                assert!(m.position().is_finite() && (0.0..=1.0).contains(&m.volume), "{} {}", m.position(), m.volume);
            }
        }
    }
}
