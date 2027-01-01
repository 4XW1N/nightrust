//! What the built-in YouTube Music player is doing: the queue, the pages of songs and the messages
//! exchanged with the hidden page (player.html) that makes the sound. Nothing here draws or blocks.
use crate::config::{LONGEST, Repeat, Service};
use crate::lyrics::Track;
use crate::media::Command;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A song (`id`) or something that opens a page of songs (`list`).
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub list: String,
    pub title: String,
    pub artist: String,
    /// The artist's page, where the song's row links to it.
    pub by: String,
    pub album: String,
    pub duration: f32,
    pub art: String,
    /// Its place in the queue before that was shuffled.
    #[serde(skip)]
    pub place: u32,
}

/// When the music stops by itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stop {
    At(Instant),
    SongEnd,
}

#[derive(Clone, Default, Debug, Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Default, Debug, Deserialize)]
#[serde(default)]
struct Answer {
    title: String,
    artist: String,
    art: String,
    shelves: Vec<Shelf>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Message {
    Ready {
        signed_in: bool,
        #[serde(default)]
        zone: String,
    },
    State { state: i32, id: String, at: f32, length: f32 },
    Page { n: u32, page: Answer },
    Failed { n: u32, why: String },
    Error {
        code: i32,
        #[serde(default)]
        id: String,
    },
    Offline,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Home,
    Library,
    Search(String),
    List(String),
    /// The page of the artist of this song.
    Artist(String),
    /// One shelf of another page, shown in full.
    Shelf,
    Queue,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Load {
    Waiting,
    Done,
    Failed(String),
}

pub struct Page {
    pub kind: Kind,
    pub title: String,
    pub artist: String,
    pub art: String,
    pub shelves: Vec<Shelf>,
    pub load: Load,
    pub scroll: f32,
    n: u32,
}

impl Page {
    fn new(kind: Kind) -> Page {
        Page { kind, title: String::new(), artist: String::new(), art: String::new(), shelves: Vec::new(), load: Load::Waiting, scroll: 0.0, n: 0 }
    }
}

/// The libraries a song can be added to.
pub struct Choice {
    pub lists: Vec<Item>,
    pub load: Load,
    n: u32,
}

/// How long a message about something done stays.
const TOLD: f32 = 4.0;
/// After this many songs the hidden page starts afresh, as YouTube's player keeps growing.
const SONGS_PER_PAGE: u32 = 12;
/// What spotify.js reports when nobody is signed in, and when a song does not start.
const NOT_SIGNED_IN: i32 = 1000;
const REFUSED: i32 = 1001;
/// Pages kept for going back.
const HISTORY: usize = 12;

pub struct Player {
    pub service: Service,
    pub queue: Vec<Item>,
    pub at: usize,
    pub playing: bool,
    pub signed_in: bool,
    pub ready: bool,
    /// Something to tell the user about playback.
    pub note: String,
    pub pages: Vec<Page>,
    pub choice: Option<Choice>,
    /// Songs being added to a library: the request, and what to say when it is done.
    saves: Vec<(u32, String)>,
    told: Option<(Instant, String)>,
    /// How many songs after the current one were added by hand.
    added: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub stop: Option<Stop>,
    /// How long the sleep timer runs once it is started.
    pub minutes: u32,
    pub volume: f32,
    /// The volume before it was muted.
    loud: f32,
    position: f32,
    since: Instant,
    length: f32,
    /// Whether music should be playing, whatever the page has reported so far.
    wants: bool,
    /// Song whose radio is to fill the queue, and the number of that request.
    radio: Option<(u32, String)>,
    /// The queue is at its end and the next song starts as soon as the radio has come.
    ahead: bool,
    failures: u32,
    loads: u32,
    offline: bool,
    /// When a page that could not be reached is loaded again by itself, and how often that was needed in a row.
    again: Option<Instant>,
    tries: u32,
    next_n: u32,
    out: Vec<Value>,
    /// Requests being answered without the page.
    direct: Vec<u32>,
    /// The time zone the page reported, such as Europe/Paris.
    pub zone: String,
    /// The hidden page should be loaded again.
    pub refresh: bool,
    /// The hidden page was closed because nothing had played for a while.
    pub asleep: bool,
    /// Something needs the closed page again.
    pub rouse: bool,
    /// Whether the page was given the current song. A new page is not told about a paused one.
    loaded: bool,
    /// The page has reported the current song playing since it was loaded.
    started: bool,
    used: Instant,
}

/// Numbers without an order, different every time.
fn chance() -> impl Iterator<Item = u64> {
    use std::hash::{BuildHasher, Hasher};
    let mut x = std::collections::hash_map::RandomState::new().build_hasher().finish() | 1;
    std::iter::repeat_with(move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x >> 8
    })
}
fn mix(items: &mut [Item]) {
    for (i, r) in (1..items.len()).rev().zip(chance()) {
        items.swap(i, r as usize % (i + 1));
    }
}

impl Player {
    pub fn new(volume: f32) -> Player {
        Player {
            service: Service::YouTubeMusic,
            queue: Vec::new(),
            at: 0,
            playing: false,
            signed_in: false,
            ready: false,
            note: String::new(),
            pages: vec![Page::new(Kind::Home)],
            choice: None,
            saves: Vec::new(),
            told: None,
            added: 0,
            shuffle: false,
            repeat: Repeat::Off,
            stop: None,
            minutes: 30,
            volume,
            loud: 0.5,
            position: 0.0,
            since: Instant::now(),
            length: 0.0,
            wants: false,
            radio: None,
            ahead: false,
            failures: 0,
            loads: 0,
            offline: false,
            again: None,
            tries: 0,
            next_n: 0,
            out: Vec::new(),
            direct: Vec::new(),
            zone: String::new(),
            refresh: false,
            asleep: false,
            rouse: false,
            loaded: true,
            started: false,
            used: Instant::now(),
        }
    }

    pub fn song(&self) -> Option<&Item> {
        self.queue.get(self.at)
    }
    pub fn length(&self) -> f32 {
        if self.length > 0.0 { self.length } else { self.song().map_or(0.0, |s| s.duration) }
    }
    pub fn position(&self) -> f32 {
        let run = if self.playing { self.since.elapsed().as_secs_f32() } else { 0.0 };
        (self.position + run).min(self.length().max(self.position))
    }
    pub fn track(&self) -> Option<Track> {
        let s = self.song()?;
        Some(Track { title: s.title.clone(), artist: s.artist.clone(), album: s.album.clone(), duration: self.length() })
    }
    pub fn page(&self) -> &Page {
        self.pages.last().expect("there is always a page")
    }
    pub fn page_mut(&mut self) -> &mut Page {
        self.pages.last_mut().expect("there is always a page")
    }
    /// Messages for the hidden page. They wait until it can take them.
    pub fn take_messages(&mut self) -> Vec<Value> {
        if self.ready { std::mem::take(&mut self.out) } else { Vec::new() }
    }

    /// Takes the requests that can be answered without the page.
    pub fn take_direct(&mut self, can: impl Fn(&Value) -> bool) -> Vec<Value> {
        let (taken, rest) = std::mem::take(&mut self.out).into_iter().partition(|m| m["do"] == "get" && can(m));
        self.out = rest;
        let taken: Vec<Value> = taken;
        self.direct.extend(taken.iter().filter_map(|m| m["n"].as_u64()).map(|n| n as u32));
        taken
    }
    /// An answer to one of those, or the request itself when the page has to answer after all.
    pub fn answered(&mut self, answer: Result<String, Value>) {
        match answer {
            Ok(text) => {
                let n = serde_json::from_str::<Value>(&text).unwrap_or_default()["n"].as_u64();
                self.direct.retain(|d| Some(*d as u64) != n);
                self.receive(&text);
            }
            Err(mut request) => {
                // Marked, or it would be asked directly again while the page starts.
                request["page"] = true.into();
                let n = request["n"].as_u64().unwrap_or(0) as u32;
                self.direct.retain(|d| *d != n);
                // Nobody waits for a page that was left meanwhile, or for the mix of an earlier song.
                if self.radio.as_ref().is_some_and(|r| r.0 == n) || self.pages.iter().any(|p| p.n == n && p.load == Load::Waiting) {
                    self.out.push(request);
                }
            }
        }
    }
    /// Answers still on their way will not come; the page is asked instead.
    pub fn end_direct(&mut self) {
        let last = self.pages.len() - 1;
        for p in self.pages[..last].iter_mut().filter(|p| p.load == Load::Waiting && self.direct.contains(&p.n)) {
            p.load = Load::Failed("This page did not load".into());
        }
        let lost = std::mem::take(&mut self.direct);
        if lost.contains(&self.page().n) {
            self.fetch();
        }
        if let Some((_, id)) = self.radio.take_if(|r| lost.contains(&r.0)) {
            let n = self.get("radio", &id);
            self.radio = Some((n, id));
        }
    }

    // ---- pages ----

    pub fn open(&mut self, kind: Kind) {
        if matches!(kind, Kind::Home | Kind::Library) {
            self.pages.clear();
        } else if self.page().kind == kind && self.page().load == Load::Done {
            return;
        } else if matches!((&kind, &self.page().kind), (Kind::Search(_), Kind::Search(_))) {
            self.pages.pop();
        }
        if self.pages.len() >= HISTORY {
            self.pages.remove(1);
        }
        self.pages.push(Page::new(kind));
        self.fetch();
    }
    pub fn open_shelf(&mut self, n: usize) {
        let Some(s) = self.page().shelves.get(n).cloned() else { return };
        let mut p = Page::new(Kind::Shelf);
        p.title = s.title;
        p.shelves = vec![Shelf { title: String::new(), items: s.items }];
        p.load = Load::Done;
        self.pages.push(p);
    }
    pub fn back(&mut self) {
        if self.pages.len() > 1 {
            self.pages.pop();
            // Its answer was lost, or it failed, while another page was open.
            if matches!(self.page().load, Load::Failed(_)) {
                self.fetch();
            }
        } else if self.page().kind != Kind::Home {
            self.open(Kind::Home);
        }
    }
    /// Asks for the current page, also again after a failure.
    pub fn fetch(&mut self) {
        let (what, arg) = match &self.page().kind {
            Kind::Home => ("home", String::new()),
            Kind::Library => ("library", String::new()),
            Kind::Search(q) => ("search", q.clone()),
            Kind::List(id) => ("list", id.clone()),
            Kind::Artist(song) => ("artist", song.clone()),
            Kind::Shelf | Kind::Queue => return self.page_mut().load = Load::Done,
        };
        // Without a connection the hidden page never got going.
        if std::mem::take(&mut self.offline) {
            self.refresh = true;
            self.again = None;
            self.note.clear();
        }
        let n = self.get(what, &arg);
        let p = self.page_mut();
        (p.n, p.load) = (n, Load::Waiting);
    }
    fn get(&mut self, what: &str, arg: &str) -> u32 {
        self.next_n += 1;
        self.out.push(json!({"do": "get", "n": self.next_n, "what": what, "arg": arg}));
        self.next_n
    }

    // ---- the menu of a song ----

    /// Puts a song after the current one and those added before it.
    pub fn add(&mut self, item: Item) {
        if item.id.is_empty() {
            return;
        }
        if self.queue.is_empty() {
            return self.play_song(item);
        }
        self.tell(format!("Added “{}” to the queue", item.title));
        self.insert(self.at + self.added + 1, item);
    }
    /// Puts a song right after the current one.
    pub fn add_next(&mut self, item: Item) {
        if item.id.is_empty() {
            return;
        }
        if self.queue.is_empty() {
            return self.play_song(item);
        }
        self.tell(format!("“{}” plays next", item.title));
        self.insert(self.at + 1, item);
    }
    fn insert(&mut self, at: usize, mut item: Item) {
        let at = at.min(self.queue.len());
        // Without the shuffling it stays behind the song it was put after.
        item.place = self.queue[at - 1].place;
        self.queue.insert(at, item);
        self.added += 1;
        if self.ahead {
            self.skip();
        }
    }
    /// Takes a song out of the queue. The current one stays.
    pub fn remove(&mut self, n: usize) {
        if n >= self.queue.len() || n == self.at {
            return;
        }
        let gone = self.queue.remove(n);
        if n < self.at {
            self.at -= 1;
        } else if n <= self.at + self.added {
            self.added -= 1;
        }
        self.tell(format!("Removed “{}” from the queue", gone.title));
    }
    pub fn open_artist(&mut self, item: &Item) {
        self.open(if item.by.is_empty() { Kind::Artist(item.id.clone()) } else { Kind::List(item.by.clone()) });
    }
    /// Asks which libraries the song can go into.
    pub fn choose(&mut self, item: &Item) {
        let n = self.get("libraries", &item.id);
        self.choice = Some(Choice { lists: Vec::new(), load: Load::Waiting, n });
    }
    /// Adds a song to a library, or to Liked Songs when it has no address.
    pub fn save(&mut self, item: &Item, to: &Item) {
        let n = self.get("save", format!("{} {}", item.id, to.list).trim_end());
        self.saves.push((n, format!("Added “{}” to {}", item.title, to.title)));
        self.tell(format!("Adding “{}” to {}…", item.title, to.title));
    }
    /// Says something for a moment.
    fn tell(&mut self, what: String) {
        self.note = what.clone();
        self.told = Some((Instant::now(), what));
    }
    /// Takes away what was said a while ago. Says whether something is still to be taken away.
    pub fn settle(&mut self) -> bool {
        let Some((since, what)) = &self.told else { return false };
        if since.elapsed().as_secs_f32() < TOLD {
            return true;
        }
        if self.note == *what {
            self.note.clear();
        }
        self.told = None;
        false
    }

    // ---- playback ----

    /// Plays one song and lets YouTube Music fill the queue with similar ones.
    pub fn play_song(&mut self, item: Item) {
        let id = item.id.clone();
        self.queue = vec![item];
        (self.at, self.added) = (0, 0);
        self.load(0.0);
        let n = self.get("radio", &id);
        self.radio = Some((n, id));
    }
    /// Fills the queue with a mix made from this song. If it is playing already, it plays on.
    pub fn start_radio(&mut self, item: Item) {
        let title = item.title.clone();
        if self.wants && !self.ahead && self.song().is_some_and(|s| s.id == item.id) {
            let id = item.id.clone();
            self.queue = vec![item];
            (self.at, self.added) = (0, 0);
            let n = self.get("radio", &id);
            self.radio = Some((n, id));
        } else {
            self.play_song(item);
        }
        self.tell(format!("Radio mix of “{title}”"));
    }
    /// Plays a list from its start, or shuffled from any of its songs.
    pub fn play_all(&mut self, items: &[Item]) {
        let songs: Vec<Item> = items.iter().filter(|i| !i.id.is_empty()).cloned().collect();
        let first = if self.shuffle && !songs.is_empty() { chance().next().unwrap_or(0) as usize % songs.len() } else { 0 };
        self.play_list(&songs, first);
    }
    /// Plays a list from its item `n`; the same song can be in it more than once.
    pub fn play_list(&mut self, items: &[Item], n: usize) {
        self.queue = items.iter().filter(|i| !i.id.is_empty()).cloned().collect();
        self.at = items.iter().take(n).filter(|i| !i.id.is_empty()).count();
        (self.radio, self.added) = (None, 0);
        self.number(0);
        if self.shuffle && self.at < self.queue.len() {
            let first = self.queue.remove(self.at);
            self.queue.insert(0, first);
            self.at = 0;
            mix(&mut self.queue[1..]);
        }
        self.load(0.0);
    }
    /// Notes the order of the songs from `from` on, for when they are shuffled.
    fn number(&mut self, from: usize) {
        let mut place = self.queue[..from].iter().map(|i| i.place + 1).max().unwrap_or(0);
        for i in &mut self.queue[from..] {
            i.place = place;
            place += 1;
        }
    }
    /// Shuffles what is still to come, or puts the queue back in order. Songs added by hand stay next.
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if self.at >= self.queue.len() {
            return;
        }
        let next = (self.at + 1 + self.added).min(self.queue.len());
        if on {
            return mix(&mut self.queue[next..]);
        }
        let mut added: Vec<Item> = self.queue.drain(self.at + 1..next).collect();
        let now = self.queue.remove(self.at);
        self.queue.sort_by_key(|i| i.place);
        self.at = self.queue.partition_point(|i| i.place < now.place);
        // Later, these belong where they are now.
        added.iter_mut().for_each(|i| i.place = now.place);
        self.queue.splice(self.at..self.at, std::iter::once(now).chain(added));
    }
    /// Off, then the whole queue, then the one song.
    pub fn next_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }
    pub fn play_queued(&mut self, n: usize) {
        if n < self.queue.len() {
            self.added = if n == self.at + 1 { self.added.saturating_sub(1) } else if n == self.at { self.added } else { 0 };
            self.at = n;
            self.load(0.0);
        }
    }
    /// Presses meant for the song before must not reach the page after it.
    fn forget_presses(&mut self) {
        self.out.retain(|m| m["do"] == "get" || m["do"] == "volume");
    }
    fn load(&mut self, at: f32) {
        let Some(id) = self.song().map(|s| s.id.clone()) else { return };
        (self.wants, self.ahead) = (true, false);
        (self.loaded, self.started) = (true, false);
        self.playing = false;
        (self.position, self.length, self.since) = (at, 0.0, Instant::now());
        self.note.clear();
        self.loads += 1;
        if self.loads > SONGS_PER_PAGE && self.service == Service::YouTubeMusic {
            return self.restart();
        }
        self.forget_presses();
        self.out.push(json!({"do": "load", "id": id, "at": at, "play": true}));
    }
    /// Whether the page has had nothing to do for this long.
    pub fn idle_for(&mut self, time: Duration) -> bool {
        let waiting = self.page().load == Load::Waiting || self.choice.as_ref().is_some_and(|c| c.load == Load::Waiting);
        if !self.ready || self.wants || self.playing || waiting || self.radio.is_some() || !self.saves.is_empty() || !self.out.is_empty() {
            self.used = Instant::now();
        }
        self.used.elapsed() >= time
    }
    /// The page is closed to save memory. The song, its place and the queue stay.
    pub fn sleep(&mut self) {
        self.stopped();
        self.asleep = true;
    }
    /// Starts with the page closed, for a user known to be signed in whose lists come directly.
    pub fn rest(&mut self) {
        self.sleep();
        self.signed_in = true;
        let n = self.page().n;
        if self.page().load != Load::Done && !self.direct.contains(&n) && !self.out.iter().any(|m| m["n"] == n) {
            self.fetch();
        }
    }
    /// Whether the closed page is needed again, for music or for a list.
    pub fn wakes(&mut self) -> bool {
        let needed = self.asleep && (self.rouse || self.wants || self.out.iter().any(|m| m["do"] == "get"));
        self.rouse = false;
        if needed {
            self.asleep = false;
            self.tell(format!("Starting {}…", self.service.name()));
        }
        needed
    }
    /// Loads a page that could not be reached again once its wait is over, as Try again does.
    pub fn retry(&mut self) {
        if self.again.is_none_or(|t| Instant::now() < t) {
            return;
        }
        self.again = None;
        if matches!(self.page().load, Load::Failed(_)) {
            self.fetch();
        }
        // Pages without a request of their own, such as the queue, need the player too.
        if std::mem::take(&mut self.offline) {
            self.refresh = true;
            self.note.clear();
        }
    }
    /// The page is going away; `Ready` picks the song up again.
    pub fn restart(&mut self) {
        self.stopped();
        self.refresh = true;
    }
    pub fn stopped(&mut self) {
        self.again = None;
        self.position = self.position();
        self.playing = false;
        self.ready = false;
        self.loads = 0;
        // Only page requests are still worth sending; playback starts from the state kept here.
        self.out.retain(|m| m["do"] == "get");
        // What the old page was still asked for gets no answer any more.
        let lost = |n: u32| !self.direct.contains(&n) && !self.out.iter().any(|m| m["n"] == n);
        if let Some(c) = self.choice.as_mut().filter(|c| c.load == Load::Waiting && lost(c.n)) {
            c.load = Load::Failed("Your libraries did not load".into());
        }
        let before = self.saves.len();
        self.saves.retain(|s| !lost(s.0));
        if self.saves.len() < before {
            self.tell("The song may not have been added".into());
        }
    }
    /// Forgets the music, for when another service takes over.
    pub fn clear(&mut self, service: Service) {
        let (shuffle, repeat, stop, minutes, loud) = (self.shuffle, self.repeat, self.stop, self.minutes, self.loud);
        *self = Player { shuffle, repeat, stop, minutes, loud, ..Player::of(service, self.volume) };
    }
    pub fn of(service: Service, volume: f32) -> Player {
        Player { service, ..Player::new(volume) }
    }

    pub fn command(&mut self, c: Command) {
        match c {
            Command::Toggle => self.set_playing(!self.wants),
            Command::Next => self.skip(),
            Command::Previous if self.ahead => self.play_queued(self.at),
            Command::Previous if self.position() > 4.0 || self.at == 0 => self.seek(0.0),
            Command::Previous => self.play_queued(self.at - 1),
            Command::Seek(to) => self.seek(to),
        }
    }
    pub fn set_playing(&mut self, on: bool) {
        if self.song().is_none() || on == self.wants {
            return;
        }
        self.position = self.position();
        if on && self.ready && !self.loaded {
            let length = self.length;
            self.load(self.position);
            self.length = length;
            return;
        }
        (self.since, self.wants) = (Instant::now(), on);
        if !on {
            self.playing = false;
            if std::mem::take(&mut self.ahead) {
                self.note.clear();
            }
            // Spotify's page gives up a song that is paused before it began, so Play loads it again.
            if self.ready && !self.started && self.service == Service::Spotify {
                self.loaded = false;
                self.out.retain(|m| m["do"] != "load");
            }
        }
        self.out.push(json!({"do": if on { "play" } else { "pause" }}));
    }
    /// Whether the music is to play, also while something else holds it up.
    pub fn meant(&self) -> bool {
        self.wants && self.song().is_some()
    }
    /// Plays, also when the system paused the page behind our back: then it has to be told again.
    pub fn insist(&mut self) {
        if !self.wants {
            self.set_playing(true);
        } else if self.loaded && !self.playing && !self.out.iter().any(|m| m["do"] == "play" || m["do"] == "load") {
            self.out.push(json!({"do": "play"}));
        }
    }
    /// The song is over.
    fn ended(&mut self) {
        if self.stop == Some(Stop::SongEnd) {
            (self.stop, self.wants, self.playing) = (None, false, false);
            self.forget_presses();
            self.out.push(json!({"do": "pause"}));
            // Play goes on with the next song.
            if self.repeat != Repeat::One && self.at + 1 < self.queue.len() {
                (self.at, self.added) = (self.at + 1, self.added.saturating_sub(1));
            }
            (self.loaded, self.position, self.length) = (false, 0.0, 0.0);
            self.tell("The sleep timer stopped the music".into());
        } else if self.repeat == Repeat::One {
            self.load(0.0);
        } else {
            self.skip();
        }
    }
    /// The sleep timer goes from off to the chosen time, to the end of the song, and off again.
    pub fn next_stop(&mut self) {
        match self.stop {
            None => self.stop_after(self.minutes),
            Some(Stop::At(_)) => self.stop = Some(Stop::SongEnd),
            Some(Stop::SongEnd) => self.stop = None,
        }
    }
    /// Starts the sleep timer, from now.
    pub fn stop_after(&mut self, minutes: u32) {
        self.minutes = minutes.clamp(1, LONGEST);
        self.stop = Some(Stop::At(Instant::now() + Duration::from_secs(self.minutes as u64 * 60)));
    }
    /// The chosen hours and minutes, while the sleep timer runs by the clock.
    pub fn stop_time(&self) -> Option<(u32, u32)> {
        matches!(self.stop, Some(Stop::At(_))).then_some((self.minutes / 60, self.minutes % 60))
    }
    pub fn stop_name(&self) -> String {
        match self.stop {
            None => "Off".into(),
            Some(Stop::SongEnd) => "End of song".into(),
            Some(Stop::At(t)) => {
                // Rounded up, so that a time just chosen is shown as it was chosen.
                let left = (t.saturating_duration_since(Instant::now()).as_secs_f64() / 60.0).ceil().max(1.0) as u32;
                match (left / 60, left % 60) {
                    (0, m) => format!("{m} min"),
                    (h, 0) => format!("{h} h"),
                    (h, m) => format!("{h} h {m} min"),
                }
            }
        }
    }
    /// Stops the music once the sleep timer is over.
    pub fn tick(&mut self) {
        if matches!(self.stop, Some(Stop::At(t)) if Instant::now() >= t) {
            self.stop = None;
            if self.wants {
                self.set_playing(false);
                self.tell("The sleep timer stopped the music".into());
            }
        }
    }
    fn skip(&mut self) {
        if self.at + 1 < self.queue.len() {
            self.play_queued(self.at + 1);
        } else if self.radio.is_some() {
            // Similar songs are still on their way.
            (self.ahead, self.loaded, self.playing) = (true, false, false);
            self.forget_presses();
            self.out.push(json!({"do": "pause"}));
            self.note = "Finding similar songs…".into();
        } else if self.repeat == Repeat::All && !self.queue.is_empty() {
            self.play_queued(0);
        } else {
            (self.wants, self.playing, self.ahead) = (false, false, false);
            self.note.clear();
            self.forget_presses();
            self.out.push(json!({"do": "pause"}));
            // The page may have moved on, or never got the song, so Play loads it again.
            (self.loaded, self.position) = (false, 0.0);
        }
    }
    pub fn seek(&mut self, to: f32) {
        if self.song().is_some() {
            (self.position, self.since) = (to, Instant::now());
            if !self.loaded {
                return;
            }
            self.out.retain(|m| m["do"] != "seek");
            self.out.push(json!({"do": "seek", "at": to}));
        }
    }
    /// Forwards, or back with a negative number of seconds.
    pub fn seek_by(&mut self, by: f32) {
        let end = if self.length() > 0.0 { (self.length() - 1.0).max(0.0) } else { f32::MAX };
        // At the very end, forwards must not go back.
        let now = self.position();
        self.seek((now + by).clamp(0.0, end.max(now)));
    }
    /// Silences the music, or gives it the volume from before.
    pub fn mute(&mut self) {
        if self.volume > 0.0 {
            self.loud = self.volume;
            self.set_volume(0.0);
        } else {
            self.set_volume(self.loud);
        }
    }
    pub fn set_volume(&mut self, to: f32) {
        self.volume = to.clamp(0.0, 1.0);
        self.out.retain(|m| m["do"] != "volume");
        self.out.push(json!({"do": "volume", "to": (self.volume * 100.0).round()}));
    }

    // ---- what the page says ----

    pub fn receive(&mut self, text: &str) {
        let Ok(m) = serde_json::from_str::<Message>(text) else { return };
        match m {
            // This page is about to be replaced; the next one says when it is ready.
            Message::Ready { .. } if self.refresh => {}
            Message::Ready { signed_in, zone } => {
                self.zone = zone;
                self.ready = true;
                (self.again, self.tries) = (None, 0);
                // A page that was only slow must not be loaded again.
                if std::mem::take(&mut self.offline) {
                    self.note.clear();
                }
                let changed = signed_in != self.signed_in;
                // Whatever asked for a sign-in has been answered.
                if changed && signed_in {
                    self.note.clear();
                }
                self.signed_in = signed_in;
                // Presses meant for an earlier page are already part of the state kept here.
                self.out.retain(|m| m["do"] == "get");
                self.set_volume(self.volume);
                // Spotify's page cannot open a song without playing it, so a paused one waits for Play.
                self.loaded = !self.ahead && (self.wants || self.service != Service::Spotify);
                self.started = false;
                if let Some(s) = self.song().filter(|_| self.loaded) {
                    let load = json!({"do": "load", "id": s.id, "at": self.position, "play": self.wants});
                    self.out.retain(|m| m["do"] != "load");
                    self.out.push(load);
                    self.loads = 1;
                }
                // Pages behind the one on show are asked for again on going back to them.
                let last = self.pages.len() - 1;
                for p in self.pages[..last].iter_mut().filter(|p| p.load == Load::Waiting) {
                    if !self.direct.contains(&p.n) && !self.out.iter().any(|m| m["n"] == p.n) {
                        p.load = Load::Failed("This page did not load".into());
                    }
                }
                // Answers to anything asked of an earlier page are lost, and signing in changes them.
                let asked = self.direct.contains(&self.page().n) || self.out.iter().any(|m| m["n"] == self.page().n);
                if changed && matches!(self.page().kind, Kind::Home | Kind::Library) || self.page().load != Load::Done && !asked {
                    self.fetch();
                }
                let (direct, out) = (&self.direct, &self.out);
                if let Some((_, id)) = self.radio.take_if(|r| !direct.contains(&r.0) && !out.iter().any(|m| m["n"] == r.0)) {
                    let n = self.get("radio", &id);
                    self.radio = Some((n, id));
                }
            }
            Message::State { state, id, at, length } => {
                if state == 1 && at > 0.0 {
                    crate::web::played();
                }
                // Reports about the song before the current one are out of date, also when it was the same song.
                if self.ahead || self.out.iter().any(|m| m["do"] == "load") || self.song().is_none_or(|s| s.id != id) {
                    return;
                }
                self.started |= state == 1 || state == 2;
                match state {
                    0 if self.wants => return self.ended(),
                    // It ended just as it was paused; Spotify's page has moved on, so Play loads it again.
                    0 if self.service == Service::Spotify => {
                        (self.playing, self.loaded, self.position) = (false, false, 0.0);
                        self.forget_presses();
                    }
                    1 => {
                        self.failures = 0;
                        self.playing = self.wants;
                    }
                    _ => self.playing = false,
                }
                if state == 1 || state == 2 {
                    (self.position, self.since) = (at, Instant::now());
                }
                // While a song loads, Spotify's page still shows the length of the one before.
                if length > 0.0 && (state != 3 || self.started) {
                    self.length = length;
                }
            }
            Message::Page { n, page } => {
                if self.radio.as_ref().is_some_and(|r| r.0 == n) {
                    let id = self.radio.take().unwrap_or_default().1;
                    // Still the same song: keep it and those added by hand, and let the rest follow.
                    if self.queue.first().is_some_and(|i| i.id == id) {
                        let had: Vec<String> = self.queue.iter().map(|i| i.id.clone()).collect();
                        let rest = page.shelves.into_iter().flat_map(|s| s.items).filter(|i| !i.id.is_empty() && !had.contains(&i.id));
                        let from = self.queue.len();
                        self.queue.extend(rest);
                        self.number(from);
                        if self.shuffle {
                            mix(&mut self.queue[from..]);
                        }
                    }
                    if std::mem::take(&mut self.ahead) {
                        self.skip();
                    }
                } else if let Some(k) = self.saves.iter().position(|s| s.0 == n) {
                    let done = self.saves.remove(k).1;
                    self.tell(done);
                } else if let Some(c) = self.choice.as_mut().filter(|c| c.n == n) {
                    c.load = Load::Done;
                    c.lists = page.shelves.into_iter().flat_map(|s| s.items).collect();
                } else if let Some(p) = self.pages.iter_mut().find(|p| p.n == n) {
                    p.load = Load::Done;
                    if !page.title.is_empty() {
                        p.title = page.title;
                    }
                    (p.artist, p.art, p.shelves) = (page.artist, page.art, page.shelves);
                }
            }
            Message::Failed { n, why } => {
                if self.radio.as_ref().is_some_and(|r| r.0 == n) {
                    self.radio = None;
                    if std::mem::take(&mut self.ahead) {
                        self.skip();
                    }
                } else if let Some(k) = self.saves.iter().position(|s| s.0 == n) {
                    self.saves.remove(k);
                    self.tell(why);
                } else if let Some(c) = self.choice.as_mut().filter(|c| c.n == n) {
                    c.load = Load::Failed(why);
                } else if let Some(p) = self.pages.iter_mut().find(|p| p.n == n) {
                    p.load = Load::Failed(why);
                }
            }
            Message::Error { code, id } => {
                // About the song before; the next one is still being looked for, or on its way to the page.
                let other = !id.is_empty() && self.song().is_none_or(|s| s.id != id);
                if self.ahead || other || self.out.iter().any(|m| m["do"] == "load") {
                    return;
                }
                // Paused while it was loading: nothing was to play, so nothing else may start.
                if !self.wants && code != NOT_SIGNED_IN {
                    (self.loaded, self.playing) = (false, false);
                    return;
                }
                let title = self.song().map_or(String::new(), |s| s.title.clone());
                self.failures = if code == NOT_SIGNED_IN { 4 } else { self.failures + 1 };
                // One song may be barred from playing here; several in a row is something else.
                if self.failures < 4 {
                    self.skip();
                }
                if self.failures >= 4 || !self.wants {
                    (self.wants, self.playing) = (false, false);
                    // The page has nothing it could go on with, so Play loads the song again.
                    self.loaded = false;
                }
                self.note = match code {
                    NOT_SIGNED_IN => "Sign in to Spotify to play songs".into(),
                    REFUSED => format!("Spotify did not start “{title}”"),
                    100 => format!("“{title}” is no longer available"),
                    101 | 150 => format!("“{title}” can't be played outside YouTube"),
                    _ => format!("“{title}” could not be played (error {code})"),
                };
            }
            Message::Offline => {
                self.offline = true;
                // A short drop heals quickly. Spotify's page may still come for three minutes, so it gets that long.
                let wait = if self.service == Service::Spotify { 180 } else { (3 << self.tries.min(5)).min(60) };
                self.tries += 1;
                self.again = Some(Instant::now() + Duration::from_secs(wait));
                self.note = format!("Can't reach {}. Check the internet connection.", self.service.name());
                // What has loaded already stays readable.
                if self.page().load != Load::Done {
                    self.page_mut().load = Load::Failed(format!("Can't reach {}", self.service.name()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_and_changes_over_as_the_chosen_service() {
        let mut m = Player::of(Service::Spotify, 0.4);
        assert!(m.service == Service::Spotify && m.volume == 0.4);
        m.clear(Service::YouTubeMusic);
        assert!(m.service == Service::YouTubeMusic && m.volume == 0.4);
    }

    #[test]
    fn added_songs_play_next_in_order_and_before_the_radio() {
        let mut m = Player::new(1.0);
        m.play_song(song("a"));
        m.add(song("b"));
        m.add(song("c"));
        let n = m.radio.clone().unwrap().0;
        m.receive(&format!(r#"{{"type":"page","n":{n},"page":{{"shelves":[{{"items":[{{"id":"a"}},{{"id":"d"}},{{"id":"b"}}]}}]}}}}"#));
        let ids = |m: &Player| m.queue.iter().map(|i| i.id.clone()).collect::<String>();
        assert_eq!(ids(&m), "abcd");
        m.command(Command::Next);
        m.add(song("e"));
        assert_eq!((ids(&m).as_str(), m.at), ("abced", 1));
        assert!(m.note.contains("queue") && m.settle());
    }
    fn ids(m: &Player) -> String {
        m.queue.iter().map(|i| i.id.as_str()).collect()
    }
    fn list(ids: &str) -> Vec<Item> {
        ids.chars().map(|c| song(&c.to_string())).collect()
    }
    fn sorted(s: &str) -> String {
        let mut c: Vec<char> = s.chars().collect();
        c.sort();
        c.into_iter().collect()
    }
    const ABC: &str = "abcdefghijklmnopqrstuvwxyz";

    #[test]
    fn shuffle_mixes_what_is_to_come_and_can_be_undone() {
        let mut p = ready();
        p.play_list(&list(ABC), 3);
        p.add(song("1"));
        p.add(song("2"));
        p.set_shuffle(true);
        assert!(ids(&p).starts_with("abcd12") && p.at == 3, "heard songs and those added stay: {}", ids(&p));
        assert!(ids(&p)[6..] != ABC[4..] && sorted(&ids(&p)[6..]) == ABC[4..], "{}", ids(&p));
        assert_eq!(loaded(&mut p), ["d"], "the music is not disturbed");
        p.set_shuffle(false);
        assert_eq!((ids(&p), p.at), (format!("abcd12{}", &ABC[4..]), 3));
        // A list played with it on starts with the song pressed, and all others follow.
        p.set_shuffle(true);
        p.play_list(&list(ABC), 5);
        assert!(p.at == 0 && ids(&p).starts_with('f') && sorted(&ids(&p)) == ABC && ids(&p)[1..] != sorted(&ids(&p)[1..]));
        p.command(Command::Next);
        let now = p.song().unwrap().id.clone();
        p.add_next(song("1"));
        p.set_shuffle(false);
        assert_eq!(p.song().unwrap().id, now);
        assert_eq!(ids(&p), ABC.replace(&now, &format!("{now}1")));
        // Nothing to shuffle is no trouble.
        let mut p = Player::new(1.0);
        p.set_shuffle(true);
        p.set_shuffle(false);
        p.play_all(&[]);
        assert!(p.song().is_none());
    }
    #[test]
    fn a_shuffled_list_starts_anywhere() {
        let mut p = ready();
        p.play_all(&list(ABC));
        assert_eq!(ids(&p), ABC);
        p.set_shuffle(true);
        let firsts: std::collections::HashSet<String> = (0..40)
            .map(|_| {
                p.play_all(&list(ABC));
                p.song().unwrap().id.clone()
            })
            .collect();
        assert!(firsts.len() > 5, "{firsts:?}");
    }
    #[test]
    fn a_shuffled_radio_keeps_its_first_song() {
        let mut p = ready();
        p.set_shuffle(true);
        p.play_song(song("0"));
        p.add(song("1"));
        let items: Vec<Value> = ABC.chars().map(|c| json!({"id": c.to_string()})).collect();
        let n = p.radio.clone().unwrap().0;
        p.receive(&json!({"type": "page", "n": n, "page": {"shelves": [{"items": items}]}}).to_string());
        assert!(ids(&p).starts_with("01") && ids(&p)[2..] != *ABC && sorted(&ids(&p)[2..]) == ABC);
        p.set_shuffle(false);
        assert_eq!(ids(&p), format!("01{ABC}"));
    }
    #[test]
    fn repeat_starts_the_queue_or_the_song_over() {
        let mut p = ready();
        p.play_list(&list("ab"), 1);
        assert_eq!(loaded(&mut p), ["b"]);
        p.next_repeat();
        say(&mut p, 1, "b", 1.0);
        say(&mut p, 0, "b", 180.0);
        assert_eq!((loaded(&mut p), p.at), (vec!["a".to_string()], 0));
        p.next_repeat();
        assert_eq!(p.repeat, Repeat::One);
        for _ in 0..3 {
            say(&mut p, 1, "a", 1.0);
            say(&mut p, 0, "a", 180.0);
            assert_eq!((loaded(&mut p), p.at, p.position() < 1.0), (vec!["a".to_string()], 0, true));
        }
        // The button still moves on, and at the end of the queue the music stops.
        p.command(Command::Next);
        assert_eq!(loaded(&mut p), ["b"]);
        p.command(Command::Next);
        assert!(!p.wants && p.at == 1);
        p.next_repeat();
        assert_eq!(p.repeat, Repeat::Off);
    }
    #[test]
    fn repeat_gives_up_when_nothing_plays() {
        let mut p = ready();
        p.repeat = Repeat::All;
        p.play_list(&list("a"), 0);
        for _ in 0..10 {
            loaded(&mut p);
            p.receive(r#"{"type":"error","code":150,"id":"a"}"#);
        }
        assert!(!p.wants && loaded(&mut p).is_empty());
    }
    #[test]
    fn songs_play_next_and_leave_the_queue() {
        let mut p = ready();
        p.play_list(&list("abcd"), 1);
        p.add(song("1"));
        p.add_next(song("2"));
        p.add(song("3"));
        assert_eq!((ids(&p).as_str(), p.at), ("ab213cd", 1));
        p.remove(1);
        p.remove(99);
        assert_eq!(p.queue.len(), 7, "the current song stays");
        p.remove(3);
        p.add(song("4"));
        assert_eq!(ids(&p), "ab234cd");
        p.remove(0);
        assert_eq!((ids(&p).as_str(), p.at, p.song().unwrap().id.as_str()), ("b234cd", 0, "b"));
        p.remove(5);
        assert_eq!(ids(&p), "b234c");
    }
    #[test]
    fn the_sleep_timer_stops_the_music() {
        let mut p = ready();
        p.play_list(&list("ab"), 0);
        let names: Vec<String> = (0..3)
            .map(|_| {
                p.next_stop();
                p.stop_name()
            })
            .collect();
        assert_eq!(names, ["30 min", "End of song", "Off"]);
        p.stop = Some(Stop::At(Instant::now() + Duration::from_secs(60)));
        p.tick();
        assert!(p.wants);
        p.stop = Some(Stop::At(Instant::now()));
        p.tick();
        assert!(!p.wants && p.stop.is_none() && p.at == 0);
        p.set_playing(true);
        p.take_messages();
        // At the end of the song the next one is ready, but silent.
        p.stop = Some(Stop::SongEnd);
        say(&mut p, 1, "a", 1.0);
        say(&mut p, 0, "a", 180.0);
        assert!(!p.wants && p.at == 1 && p.stop.is_none() && loaded(&mut p).is_empty());
        p.command(Command::Toggle);
        assert_eq!(loaded(&mut p), ["b"]);
    }
    #[test]
    fn the_sleep_timer_takes_any_time_up_to_a_day() {
        let mut p = ready();
        assert_eq!(p.stop_time(), None);
        for (m, name, time) in [(0, "1 min", (0, 1)), (59, "59 min", (0, 59)), (60, "1 h", (1, 0)), (437, "7 h 17 min", (7, 17)), (1439, "23 h 59 min", (23, 59)), (9999, "24 h", (24, 0))] {
            p.stop_after(m);
            assert_eq!((p.stop_name().as_str(), p.stop_time()), (name, Some(time)));
        }
        // It is remembered for the next time.
        p.stop_after(95);
        p.next_stop();
        assert_eq!((p.stop, p.stop_time()), (Some(Stop::SongEnd), None));
        p.next_stop();
        p.next_stop();
        assert_eq!(p.stop_name(), "1 h 35 min");
    }
    #[test]
    fn seeking_in_steps_stays_in_the_song() {
        let mut p = ready();
        p.play_list(&list("a"), 0);
        p.take_messages();
        p.seek_by(-10.0);
        assert_eq!(p.position(), 0.0);
        p.seek_by(30.0);
        assert!((p.position() - 30.0).abs() < 0.5);
        p.seek_by(1000.0);
        assert!((p.position() - 199.0).abs() < 0.5);
        p.seek(199.8);
        p.seek_by(5.0);
        assert!(p.position() >= 199.8);
    }
    #[test]
    fn muting_brings_the_volume_back() {
        let mut p = Player::new(0.4);
        p.mute();
        assert_eq!(p.volume, 0.0);
        p.mute();
        assert_eq!(p.volume, 0.4);
        let mut p = Player::new(0.0);
        p.mute();
        assert_eq!(p.volume, 0.5);
    }
    #[test]
    fn the_modes_outlive_a_change_of_service() {
        let mut p = Player::new(1.0);
        p.set_shuffle(true);
        p.next_repeat();
        p.stop_after(95);
        p.clear(Service::Spotify);
        assert!(p.shuffle && p.repeat == Repeat::All && p.stop.is_some() && p.minutes == 95);
    }
    #[test]
    fn saving_and_artists() {
        let mut m = Player::new(1.0);
        m.receive(r#"{"type":"ready","signed_in":true}"#);
        m.save(&song("a"), &Item { title: "Liked Songs".into(), ..Item::default() });
        assert!(m.take_messages().iter().any(|m| m["what"] == "save" && m["arg"] == "a"));
        let n = m.saves[0].0;
        m.receive(&format!(r#"{{"type":"page","n":{n},"page":{{}}}}"#));
        assert_eq!(m.note, "Added “Song a” to Liked Songs");
        m.save(&song("b"), &Item::default());
        let n = m.saves[0].0;
        m.receive(&format!(r#"{{"type":"failed","n":{n},"why":"No"}}"#));
        assert_eq!((m.note.as_str(), m.saves.len()), ("No", 0));
        m.open_artist(&song("a"));
        assert_eq!(m.page().kind, Kind::Artist("a".into()));
        m.open_artist(&Item { by: "UC1".into(), ..song("a") });
        assert_eq!(m.page().kind, Kind::List("UC1".into()));
    }
    fn song(id: &str) -> Item {
        Item { id: id.into(), title: format!("Song {id}"), artist: "Someone".into(), duration: 200.0, ..Item::default() }
    }
    fn ready() -> Player {
        let mut p = Player::new(1.0);
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        p.take_messages();
        p
    }
    fn say(p: &mut Player, state: i32, id: &str, at: f32) {
        p.receive(&json!({"type": "state", "state": state, "id": id, "at": at, "length": 180.0}).to_string());
    }
    fn loaded(p: &mut Player) -> Vec<String> {
        p.take_messages().iter().filter(|m| m["do"] == "load").map(|m| m["id"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_slow_page_is_used_when_it_comes() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"offline"}"#);
        assert!(matches!(p.page().load, Load::Failed(_)) && !p.note.is_empty());
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        assert!(!p.refresh && p.note.is_empty());
        assert!(p.take_messages().iter().any(|m| m["do"] == "get"));
    }
    #[test]
    fn a_page_out_of_reach_is_tried_again_by_itself() {
        let mut p = Player::new(1.0);
        let wait = |p: &Player| p.again.unwrap().saturating_duration_since(Instant::now()).as_secs_f32().round();
        for secs in [3.0, 6.0, 12.0, 24.0, 48.0, 60.0, 60.0] {
            p.receive(r#"{"type":"offline"}"#);
            assert_eq!(wait(&p), secs);
            p.retry();
            assert!(!p.refresh && !p.note.is_empty(), "too early");
            p.again = Some(Instant::now());
            p.retry();
            assert!(std::mem::take(&mut p.refresh) && p.note.is_empty() && p.page().load == Load::Waiting);
            p.retry();
            assert!(!p.refresh, "once is enough");
        }
        // The page is back: its lists are asked for, and the next drop starts from a short wait.
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        assert!(p.take_messages().iter().any(|m| m["do"] == "get"));
        p.receive(r#"{"type":"offline"}"#);
        assert_eq!(wait(&p), 3.0);
        // Try again does not leave a second load behind.
        p.fetch();
        assert!(std::mem::take(&mut p.refresh) && p.again.is_none());
        // On the queue there is nothing to ask for, but the player is still needed.
        let mut p = Player::new(1.0);
        p.pages = vec![Page::new(Kind::Queue)];
        p.page_mut().load = Load::Done;
        p.receive(r#"{"type":"offline"}"#);
        p.again = Some(Instant::now());
        p.retry();
        assert!(p.refresh && p.note.is_empty());
        // Spotify's page may only be slow.
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"offline"}"#);
        assert_eq!(wait(&p), 180.0);
    }
    #[test]
    fn a_late_error_of_the_song_before_does_not_skip_the_new_one() {
        let mut p = ready();
        p.play_list(&[song("a"), song("b"), song("c")], 0);
        loaded(&mut p);
        // Chosen in the same moment, so the page has not heard of it yet.
        p.play_queued(1);
        p.receive(r#"{"type":"error","code":150,"id":"a"}"#);
        p.receive(r#"{"type":"error","code":150}"#);
        assert_eq!((loaded(&mut p), p.at), (vec!["b".to_string()], 1));
        p.receive(r#"{"type":"error","code":150,"id":"a"}"#);
        assert!(p.at == 1 && p.note.is_empty());
        p.receive(r#"{"type":"error","code":150,"id":"b"}"#);
        assert_eq!(p.at, 2);
    }
    #[test]
    fn a_song_twice_in_a_list_plays_from_the_one_pressed() {
        let mut p = ready();
        let album = Item { list: "x".into(), ..Item::default() };
        p.play_list(&[album, song("a"), song("b"), song("a"), song("c")], 3);
        assert_eq!((p.at, p.queue.len()), (2, 4));
        p.skip();
        assert_eq!(p.song().map(|s| s.id.as_str()), Some("c"));
    }
    #[test]
    fn the_queue_plays_on_by_itself() {
        let mut p = ready();
        p.play_list(&[song("a"), song("b")], 0);
        assert_eq!(loaded(&mut p), ["a"]);
        say(&mut p, 1, "a", 0.0);
        assert!(p.playing && p.length() == 180.0);
        say(&mut p, 0, "a", 180.0);
        assert_eq!(loaded(&mut p), ["b"]);
        // A late report about the first song changes nothing.
        say(&mut p, 0, "a", 180.0);
        assert_eq!(p.song().unwrap().id, "b");
        say(&mut p, 1, "b", 0.0);
        say(&mut p, 0, "b", 180.0);
        assert!(!p.playing && p.song().unwrap().id == "b");
    }

    #[test]
    fn a_single_song_is_followed_by_similar_ones() {
        let mut p = ready();
        p.play_song(song("a"));
        let n = p.take_messages().iter().find(|m| m["what"] == "radio").unwrap()["n"].clone();
        let items = json!([{"id": "a", "title": "A"}, {"id": "b", "title": "B"}, {"list": "VLx", "title": "Not a song"}]);
        p.receive(&json!({"type": "page", "n": n, "page": {"shelves": [{"items": items}]}}).to_string());
        assert_eq!(p.queue.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn songs_that_cannot_play_are_skipped_but_not_forever() {
        let mut p = ready();
        let list: Vec<Item> = (0..9).map(|n| song(&n.to_string())).collect();
        p.play_list(&list, 0);
        for _ in 0..6 {
            p.take_messages();
            p.receive(r#"{"type":"error","code":150}"#);
        }
        assert_eq!(p.at, 3);
        assert!(!p.playing && p.note.contains("can't be played"));
    }

    #[test]
    fn signing_in_takes_the_request_to_sign_in_away() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        p.note = "Sign in to Spotify to play songs".into();
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        assert!(!p.note.is_empty());
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        assert!(p.note.is_empty());
    }
    #[test]
    fn the_length_of_the_song_before_is_not_shown() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_list(&[song("a"), song("b")], 0);
        p.take_messages();
        p.receive(r#"{"type":"state","state":3,"id":"a","at":0,"length":140}"#);
        assert_eq!(p.length(), 200.0);
        p.receive(r#"{"type":"state","state":1,"id":"a","at":0,"length":162}"#);
        assert_eq!(p.length(), 162.0);
    }
    #[test]
    fn music_the_system_paused_is_asked_to_play_again() {
        let mut p = Player::of(Service::YouTubeMusic, 1.0);
        p.insist();
        assert!(!p.meant() && p.take_messages().is_empty());
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_list(&[song("a"), song("b")], 0);
        assert_eq!(loaded(&mut p), ["a"]);
        p.receive(r#"{"type":"state","state":1,"id":"a","at":5,"length":162}"#);
        p.insist();
        assert!(p.meant() && p.playing && p.take_messages().is_empty());
        // Nobody asked for this pause.
        p.receive(r#"{"type":"state","state":2,"id":"a","at":6,"length":162}"#);
        assert!(p.meant() && !p.playing);
        p.insist();
        p.insist();
        assert_eq!(p.take_messages().iter().filter(|m| m["do"] == "play").count(), 1);
        p.set_playing(false);
        assert!(!p.meant());
        p.take_messages();
        p.insist();
        assert!(p.meant() && p.take_messages().iter().filter(|m| m["do"] == "play").count() == 1);
    }
    #[test]
    fn a_song_that_is_still_loading_can_be_paused() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_list(&[song("a"), song("b")], 0);
        assert_eq!(loaded(&mut p), ["a"]);
        p.set_playing(false);
        assert!(!p.playing && p.take_messages().iter().any(|m| m["do"] == "pause"));
        p.set_playing(false);
        assert!(p.take_messages().is_empty());
        p.set_playing(true);
        assert_eq!(loaded(&mut p), ["a"]);
    }
    #[test]
    fn spotify_without_an_account_stops_at_once() {
        let mut p = ready();
        p.clear(Service::Spotify);
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        p.play_list(&[song("a"), song("b")], 0);
        p.take_messages();
        p.receive(r#"{"type":"error","code":1000}"#);
        assert!(p.at == 0 && !p.playing && p.note.contains("Sign in"));
        // Its page is not renewed: that would cut into the music.
        for _ in 0..20 {
            p.play_queued(0);
        }
        assert!(!p.refresh);
    }

    #[test]
    fn a_new_page_picks_the_song_up_again() {
        let mut p = ready();
        p.play_list(&[song("a")], 0);
        assert_eq!(loaded(&mut p), ["a"]);
        say(&mut p, 1, "a", 42.0);
        p.stopped();
        p.set_playing(true);
        assert!(p.take_messages().is_empty());
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        let m = p.take_messages().into_iter().find(|m| m["do"] == "load").unwrap();
        assert!(m["at"].as_f64().unwrap() >= 42.0 && m["play"] == true);
    }

    #[test]
    fn an_idle_page_is_closed_and_comes_back() {
        let now = Duration::ZERO;
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        let n = p.page().n;
        p.receive(&json!({"type": "page", "n": n, "page": {"shelves": []}}).to_string());
        p.take_messages();
        // While a list is on its way the page stays, however short the wait is.
        let soon = Duration::from_millis(30);
        p.open(Kind::Search("y".into()));
        p.take_messages();
        std::thread::sleep(soon * 2);
        assert!(!p.idle_for(soon));
        let n = p.page().n;
        p.receive(&json!({"type": "page", "n": n, "page": {"shelves": []}}).to_string());
        assert!(!p.idle_for(soon));
        std::thread::sleep(soon * 2);
        assert!(p.idle_for(soon));
        p.play_list(&[song("a"), song("b")], 0);
        p.take_messages();
        say(&mut p, 1, "a", 42.0);
        assert!(!p.idle_for(Duration::from_secs(60)) && !p.wakes());
        p.set_playing(false);
        p.take_messages();
        assert!(!p.idle_for(Duration::from_secs(60)) && p.idle_for(now));
        p.sleep();
        assert!(!p.wakes() && p.queue.len() == 2 && p.position() >= 42.0);
        // Moving about in the paused song needs no page.
        p.seek(50.0);
        p.set_volume(0.5);
        assert!(!p.wakes());
        // A list does, and leaves the song paused.
        p.open(Kind::Search("x".into()));
        assert!(p.wakes() && !p.wakes());
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        let sent = p.take_messages();
        assert!(sent.iter().any(|m| m["what"] == "search") && sent.iter().all(|m| m["do"] == "get" || m["do"] == "volume"));
        // Play then starts our song where it was, not whatever Spotify has open.
        p.set_playing(true);
        let sent = p.take_messages();
        assert!(sent.len() == 1 && sent[0]["do"] == "load" && sent[0]["id"] == "a" && sent[0]["at"] == 50.0);
        assert!(p.length() == 180.0);
        // Play also wakes it by itself.
        p.set_playing(false);
        p.sleep();
        p.set_playing(true);
        assert!(p.wakes());
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        let sent = p.take_messages();
        assert!(sent.iter().any(|m| m["do"] == "load" && m["play"] == true) && sent.iter().all(|m| m["do"] != "play"));
    }

    #[test]
    fn after_the_last_song_play_starts_ours_again() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_list(&[song("a")], 0);
        assert_eq!(loaded(&mut p), ["a"]);
        say(&mut p, 1, "a", 170.0);
        say(&mut p, 0, "a", 0.0);
        assert!(!p.wants && !p.playing && p.position() == 0.0);
        assert!(p.take_messages().iter().any(|m| m["do"] == "pause"));
        p.set_playing(true);
        let sent = p.take_messages();
        assert!(sent.iter().any(|m| m["do"] == "load" && m["id"] == "a" && m["at"] == 0.0) && sent.iter().all(|m| m["do"] != "play"));
    }

    #[test]
    fn pausing_a_song_that_is_still_loading_starts_nothing_else() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_list(&[song("a"), song("b")], 0);
        assert_eq!(loaded(&mut p), ["a"]);
        p.set_playing(false);
        assert!(p.take_messages().iter().any(|m| m["do"] == "pause"));
        p.receive(r#"{"type":"error","code":1001}"#);
        assert!(p.song().unwrap().id == "a" && !p.wants && loaded(&mut p).is_empty());
        // Play loads it again; once it has begun, pausing keeps it loaded.
        p.set_playing(true);
        assert_eq!(loaded(&mut p), ["a"]);
        say(&mut p, 1, "a", 3.0);
        p.set_playing(false);
        p.take_messages();
        p.set_playing(true);
        assert!(loaded(&mut p).is_empty());
        // A song that fails while it should play is still passed over.
        p.receive(r#"{"type":"error","code":1001}"#);
        assert_eq!(p.song().unwrap().id, "b");
    }

    #[test]
    fn the_hidden_page_is_renewed_now_and_then() {
        let mut p = ready();
        let list: Vec<Item> = (0..30).map(|n| song(&n.to_string())).collect();
        p.play_list(&list, 0);
        for _ in 0..SONGS_PER_PAGE {
            assert!(!p.refresh);
            p.command(Command::Next);
        }
        assert!(p.refresh && !p.ready);
        p.refresh = false;
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        assert_eq!(loaded(&mut p), [SONGS_PER_PAGE.to_string()]);
    }

    #[test]
    fn lists_can_come_without_the_page() {
        let can = |m: &Value| m["what"] == "list";
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true,"zone":"Europe/Paris"}"#);
        assert_eq!(p.zone, "Europe/Paris");
        p.take_messages();
        p.sleep();
        p.open(Kind::List("/album/a".into()));
        let r = p.take_direct(can).pop().unwrap();
        // The closed page stays closed.
        assert!(!p.wakes() && p.page().load == Load::Waiting);
        p.answered(Ok(json!({"type": "page", "n": r["n"], "page": {"title": "A"}}).to_string()));
        assert!(p.page().load == Load::Done && p.page().title == "A" && !p.wakes());
        // What fails is asked of the page, unless it was left.
        p.open(Kind::List("/album/b".into()));
        let r = p.take_direct(can).pop().unwrap();
        p.answered(Err(r));
        assert!(p.wakes());
        p.open(Kind::List("/album/c".into()));
        let r = p.take_direct(can).pop().unwrap();
        p.back();
        p.out.clear();
        p.answered(Err(r));
        assert!(p.out.is_empty());
        // Switched off while waiting.
        p.open(Kind::List("/album/d".into()));
        p.take_direct(can);
        p.end_direct();
        assert!(p.out.iter().any(|m| m["arg"] == "/album/d") && p.direct.is_empty());
    }
    #[test]
    fn pages_answer_their_own_request() {
        let mut p = ready();
        p.open(Kind::Search("one".into()));
        let old = p.page().n;
        p.open(Kind::Search("two".into()));
        p.receive(&json!({"type": "page", "n": old, "page": {"shelves": [{"title": "Old", "items": []}]}}).to_string());
        assert_eq!(p.page().load, Load::Waiting);
        let n = p.page().n;
        p.receive(&json!({"type": "failed", "n": n, "why": "no"}).to_string());
        assert_eq!(p.page().load, Load::Failed("no".into()));
        p.back();
        assert_eq!(p.page().kind, Kind::Home);
    }

    // ---- random use ----

    /// Stands in for the hidden page and for the requests answered without it.
    struct Sim {
        p: Player,
        without_page: bool,
        /// Open and ready; otherwise it is starting, unless the player sleeps.
        up: bool,
        asked: Vec<Value>,
        direct: Vec<Value>,
        /// The song the page was given: its address, whether it plays and whether it has begun.
        now: Option<(String, bool, bool)>,
        wrong: Vec<&'static str>,
        trace: Vec<String>,
        seed: u64,
    }
    impl Sim {
        fn new(seed: u64) -> Sim {
            let service = if seed % 4 == 0 { Service::YouTubeMusic } else { Service::Spotify };
            let mut p = Player::of(service, 1.0);
            p.fetch();
            let seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            Sim { without_page: seed >> 40 & 1 == 1 && service == Service::Spotify, p, up: false, asked: vec![], direct: vec![], now: None, wrong: vec![], trace: vec![], seed }
        }
        fn random(&mut self, below: usize) -> usize {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            (self.seed >> 20) as usize % below
        }
        fn spotify(&self) -> bool {
            self.p.service == Service::Spotify
        }
        fn gone(&mut self) {
            self.up = false;
            self.asked.clear();
            self.now = None;
        }
        /// The same steps as `run_player` in main.rs.
        fn pump(&mut self, rest: bool) {
            if self.without_page {
                self.direct.extend(self.p.take_direct(|m| matches!(m["what"].as_str(), Some("home" | "library" | "search" | "list"))));
            }
            if rest {
                self.p.used = Instant::now().checked_sub(Duration::from_secs(9)).unwrap();
            }
            if !self.p.wakes() && self.spotify() && !self.p.asleep && rest && self.p.idle_for(Duration::from_secs(5)) {
                self.p.sleep();
                self.gone();
            }
            if std::mem::take(&mut self.p.refresh) {
                self.gone();
            }
            for m in self.p.take_messages() {
                match m["do"].as_str().unwrap() {
                    "load" => self.now = Some((m["id"].as_str().unwrap().into(), m["play"] == true, false)),
                    "get" => self.asked.push(m),
                    "play" => match &mut self.now {
                        Some(n) => n.1 = true,
                        None => self.wrong.push("Play pressed with no song of ours in the page"),
                    },
                    "pause" => match &mut self.now {
                        Some(n) if n.2 || !self.p.service.eq(&Service::Spotify) => n.1 = false,
                        _ => self.now = None,
                    },
                    _ => {}
                }
            }
        }
        fn page(&self, request: &Value) -> String {
            let n = &request["n"];
            let items: Vec<Value> = (0..3).map(|k| json!({"id": format!("r{n}{k}"), "title": "R"})).collect();
            json!({"type": "page", "n": n, "page": {"title": "T", "shelves": [{"title": "S", "items": items}]}}).to_string()
        }
        fn state(&mut self, state: i32) {
            let Some(n) = &mut self.now else { return };
            n.2 = true;
            let id = n.0.clone();
            if state == 0 {
                // YouTube's player keeps a video that ended and Play starts it again.
                self.now = if self.p.service == Service::Spotify { None } else { Some((id.clone(), false, true)) };
            }
            say(&mut self.p, state, &id, 3.0);
        }
        fn step(&mut self) {
            let k = self.random(26);
            self.trace.push(k.to_string());
            let id = format!("s{}", self.random(5));
            match k {
                0 => self.p.open(Kind::Home),
                1 => self.p.open(Kind::Library),
                2 => self.p.open(Kind::Search(id)),
                3 => self.p.open(Kind::List(id)),
                4 => self.p.open_artist(&song(&id)),
                5 | 6 => self.p.back(),
                7 => self.p.play_song(song(&id)),
                8 => self.p.play_list(&[song("s0"), song("s1"), song("s2")], id[1..].parse::<usize>().unwrap_or(0) % 3),
                9 | 10 => self.p.command(Command::Next),
                11 => self.p.command(Command::Previous),
                12 | 13 => self.p.command(Command::Toggle),
                14 => self.p.seek(20.0),
                15 => self.p.add(song(&id)),
                16 => self.p.choose(&song(&id)),
                17 => self.p.save(&song(&id), &Item::default()),
                18 if self.up && !self.asked.is_empty() => {
                    let r = self.asked.remove(0);
                    let text = self.page(&r);
                    self.p.receive(&text);
                }
                19 if self.up && !self.asked.is_empty() => {
                    let r = self.asked.remove(0);
                    self.p.receive(&json!({"type": "failed", "n": r["n"], "why": "no"}).to_string());
                }
                20 if !self.direct.is_empty() => {
                    let r = self.direct.remove(0);
                    let a = if self.random(2) == 0 { Ok(self.page(&r)) } else { Err(r) };
                    self.p.answered(a);
                }
                21 if self.without_page => {
                    self.direct.clear();
                    self.p.end_direct();
                }
                22 if self.up && self.now.as_ref().is_some_and(|n| n.1) => self.state(1),
                23 if self.up && self.now.as_ref().is_some_and(|n| n.1 && n.2) => self.state(0),
                24 if self.up && self.now.as_ref().is_some_and(|n| n.1 && !n.2) => {
                    self.now = None;
                    self.p.receive(&json!({"type": "error", "code": if self.spotify() { 1001 } else { 150 }}).to_string());
                }
                // The engine crashed, or the page was loaded again.
                25 => {
                    if self.up {
                        self.gone();
                        self.p.restart();
                    }
                }
                _ => {}
            }
            // Often several things happen before the page hears of the first.
            if self.random(3) > 0 {
                let rest = self.random(4) == 0;
                self.pump(rest);
            }
            if !self.up && !self.p.asleep && self.random(3) == 0 {
                self.ready();
            }
        }
        fn ready(&mut self) {
            self.up = true;
            self.p.receive(r#"{"type":"ready","signed_in":true}"#);
        }
        /// Everything still on its way arrives. Afterwards nothing may be left hanging.
        fn settle(&mut self) {
            for _ in 0..12 {
                self.pump(false);
                if !self.up && !self.p.asleep {
                    self.ready();
                    self.pump(false);
                }
                for r in std::mem::take(&mut self.direct).into_iter().chain(std::mem::take(&mut self.asked)) {
                    let text = self.page(&r);
                    if self.p.direct.iter().any(|n| r["n"] == *n) { self.p.answered(Ok(text)) } else { self.p.receive(&text) }
                }
                if self.now.as_ref().is_some_and(|n| n.1) {
                    self.state(1);
                }
            }
        }
        fn check(&mut self) {
            self.settle();
            let p = &self.p;
            let mut wrong = vec![];
            if p.radio.is_some() { wrong.push("suggestions never arrive"); }
            if !p.saves.is_empty() { wrong.push("adding a song never ends"); }
            if !p.direct.is_empty() { wrong.push("a direct request is never answered"); }
            if p.choice.as_ref().is_some_and(|c| c.load == Load::Waiting) { wrong.push("the list of libraries never loads"); }
            if !p.queue.is_empty() && p.at >= p.queue.len() { wrong.push("no current song"); }
            if !p.position().is_finite() { wrong.push("position"); }
            let sounds = self.now.as_ref().filter(|n| n.1).map(|n| n.0.clone());
            if p.wants && sounds != p.song().map(|s| s.id.clone()) { wrong.push("shows playing, but another song or none sounds"); }
            if p.wants && !p.playing { wrong.push("should play but does not"); }
            if !p.wants && sounds.is_some() { wrong.push("sounds although stopped"); }
            self.wrong.extend(wrong);
            for _ in 0..HISTORY + 1 {
                if self.p.page().load == Load::Waiting {
                    self.wrong.push("a page loads forever");
                }
                self.p.back();
                self.settle();
            }
            // Play always gives sound in the end.
            if self.p.song().is_some() && !self.p.wants {
                self.p.set_playing(true);
                self.settle();
                if !self.p.playing { self.wrong.push("Play does nothing"); }
            }
        }
    }

    #[test]
    fn random_use_leaves_nothing_hanging() {
        let mut found = std::collections::BTreeMap::<&str, (usize, String)>::new();
        for steps in [2, 3, 4, 5, 6, 8, 12, 25, 60] {
            for seed in 1..3000 {
                let mut s = Sim::new(seed);
                for _ in 0..steps {
                    s.step();
                }
                s.check();
                s.wrong.sort();
                s.wrong.dedup();
                for w in &s.wrong {
                    let example = || format!("{:?}, without page {}: {}", if s.spotify() { "Spotify" } else { "YouTube" }, s.without_page, s.trace.join(" "));
                    found.entry(w).or_insert_with(|| (0, example())).0 += 1;
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn next_waits_for_the_suggestions() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_song(song("a"));
        let n = p.take_messages().iter().find(|m| m["what"] == "radio").unwrap()["n"].clone();
        say(&mut p, 1, "a", 3.0);
        p.command(Command::Next);
        p.take_messages();
        p.receive(&json!({"type": "page", "n": n, "page": {"shelves": [{"items": [{"id": "b", "title": "B"}]}]}}).to_string());
        assert_eq!(loaded(&mut p), ["b"]);
    }

    #[test]
    fn a_radio_mix_keeps_the_song_that_plays() {
        let mut m = Player::new(1.0);
        m.play_list(&[song("a"), song("b"), song("c")], 1);
        m.receive(r#"{"type":"ready","signed_in":true}"#);
        m.take_messages();
        m.start_radio(song("b"));
        assert_eq!((m.queue.len(), m.at), (1, 0));
        assert!(m.note.contains("Radio mix"));
        assert!(!m.out.iter().any(|m| m["do"] == "load"), "the song must not start again");
        let n = m.radio.clone().unwrap().0;
        m.receive(&format!(r#"{{"type":"page","n":{n},"page":{{"shelves":[{{"items":[{{"id":"b"}},{{"id":"x"}}]}}]}}}}"#));
        assert_eq!(m.queue.iter().map(|i| i.id.as_str()).collect::<String>(), "bx");
        // Another song starts at once.
        m.start_radio(song("d"));
        assert!(m.out.iter().any(|m| m["do"] == "load" && m["id"] == "d"));
    }
    #[test]
    fn a_radio_mix_comes_directly_or_from_the_page() {
        let can = |r: &Value| r["page"].is_null() && r["what"] == "radio";
        let mut p = Player::of(Service::Spotify, 1.0);
        p.start_radio(song("a"));
        let first = p.take_direct(can).pop().unwrap();
        // The page getting ready meanwhile asks nothing twice.
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        assert!(p.take_direct(can).is_empty());
        assert_eq!(p.radio.as_ref().unwrap().0, first["n"].as_u64().unwrap() as u32);
        // Refused: the page is asked.
        p.answered(Err(first));
        assert!(p.take_direct(can).is_empty());
        assert!(p.out.iter().any(|m| m["what"] == "radio" && m["page"] == true));
        // Lost on the way: asked again.
        p.start_radio(song("b"));
        let lost = p.take_direct(can).pop().unwrap();
        p.end_direct();
        assert_ne!(p.take_direct(can).pop().unwrap()["n"], lost["n"]);
        // The mix of an earlier song is of no use.
        p.start_radio(song("c"));
        p.answered(Err(lost));
        assert!(!p.out.iter().any(|m| m["what"] == "radio" && m["arg"] == "b" && m["page"] == true));
    }
    /// With lists that come directly, the page stays closed until a song is played or a request fails.
    #[test]
    fn the_page_stays_closed_while_lists_come_directly() {
        let can = |r: &Value| r["page"].is_null();
        let mut p = Player::of(Service::Spotify, 1.0);
        p.rest();
        assert!(p.asleep && p.signed_in);
        let home = p.take_direct(can).pop().unwrap();
        assert_eq!(home["what"], "home");
        assert!(!p.wakes());
        // Showing the window again asks nothing twice.
        p.rest();
        assert!(p.take_direct(can).is_empty() && !p.wakes());
        p.answered(Ok(json!({"type": "page", "n": home["n"], "page": {"shelves": []}}).to_string()));
        assert_eq!(p.page().load, Load::Done);
        assert!(!p.wakes());

        p.open(Kind::Search("laufey".into()));
        let search = p.take_direct(can).pop().unwrap();
        assert!(!p.wakes());
        p.answered(Err(search));
        assert!(p.take_direct(can).is_empty(), "a refused request must go to the page");
        assert!(p.wakes());

        let mut p = Player::of(Service::Spotify, 1.0);
        p.rest();
        p.take_direct(can);
        p.play_song(Item { id: "a".into(), ..Item::default() });
        assert!(p.wakes(), "sound needs the page");
    }
}
