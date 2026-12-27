//! What the built-in YouTube Music player is doing: the queue, the pages of songs and the messages
//! exchanged with the hidden page (player.html) that makes the sound. Nothing here draws or blocks.
use crate::config::Service;
use crate::lyrics::Track;
use crate::media::Command;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Instant;

/// A song (`id`) or something that opens a page of songs (`list`).
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub list: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f32,
    pub art: String,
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
    Ready { signed_in: bool },
    State { state: i32, id: String, at: f32, length: f32 },
    Page { n: u32, page: Answer },
    Failed { n: u32, why: String },
    Error { code: i32 },
    Offline,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Home,
    Library,
    Search(String),
    List(String),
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
    pub volume: f32,
    position: f32,
    since: Instant,
    length: f32,
    /// Whether music should be playing, whatever the page has reported so far.
    wants: bool,
    /// Song whose radio is to fill the queue, and the number of that request.
    radio: Option<(u32, String)>,
    failures: u32,
    loads: u32,
    offline: bool,
    next_n: u32,
    out: Vec<Value>,
    /// The hidden page should be loaded again.
    pub refresh: bool,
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
            volume,
            position: 0.0,
            since: Instant::now(),
            length: 0.0,
            wants: false,
            radio: None,
            failures: 0,
            loads: 0,
            offline: false,
            next_n: 0,
            out: Vec::new(),
            refresh: false,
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
            Kind::Shelf | Kind::Queue => return self.page_mut().load = Load::Done,
        };
        // Without a connection the hidden page never got going.
        self.refresh |= std::mem::take(&mut self.offline);
        let n = self.get(what, &arg);
        let p = self.page_mut();
        (p.n, p.load) = (n, Load::Waiting);
    }
    fn get(&mut self, what: &str, arg: &str) -> u32 {
        self.next_n += 1;
        self.out.push(json!({"do": "get", "n": self.next_n, "what": what, "arg": arg}));
        self.next_n
    }

    // ---- playback ----

    /// Plays one song and lets YouTube Music fill the queue with similar ones.
    pub fn play_song(&mut self, item: Item) {
        let id = item.id.clone();
        self.queue = vec![item];
        self.at = 0;
        self.load(0.0);
        let n = self.get("radio", &id);
        self.radio = Some((n, id));
    }
    /// Plays a list from one of its songs.
    pub fn play_list(&mut self, items: &[Item], id: &str) {
        self.queue = items.iter().filter(|i| !i.id.is_empty()).cloned().collect();
        self.at = self.queue.iter().position(|i| i.id == id).unwrap_or(0);
        self.radio = None;
        self.load(0.0);
    }
    pub fn play_queued(&mut self, n: usize) {
        if n < self.queue.len() {
            self.at = n;
            self.load(0.0);
        }
    }
    fn load(&mut self, at: f32) {
        let Some(id) = self.song().map(|s| s.id.clone()) else { return };
        self.wants = true;
        self.playing = false;
        (self.position, self.length, self.since) = (at, 0.0, Instant::now());
        self.note.clear();
        self.loads += 1;
        if self.loads > SONGS_PER_PAGE && self.service == Service::YouTubeMusic {
            return self.restart();
        }
        self.out.retain(|m| m["do"] != "load");
        self.out.push(json!({"do": "load", "id": id, "at": at, "play": true}));
    }
    /// The page is going away; `Ready` picks the song up again.
    pub fn restart(&mut self) {
        self.stopped();
        self.refresh = true;
    }
    pub fn stopped(&mut self) {
        self.position = self.position();
        self.playing = false;
        self.ready = false;
        self.loads = 0;
        // Only page requests are still worth sending; playback starts from the state kept here.
        self.out.retain(|m| m["do"] == "get");
    }
    /// Forgets the music, for when another service takes over.
    pub fn clear(&mut self, service: Service) {
        *self = Player::of(service, self.volume);
    }
    pub fn of(service: Service, volume: f32) -> Player {
        Player { service, ..Player::new(volume) }
    }

    pub fn command(&mut self, c: Command) {
        match c {
            Command::Toggle => self.set_playing(!self.wants),
            Command::Next => self.skip(),
            Command::Previous if self.position() > 4.0 || self.at == 0 => self.seek(0.0),
            Command::Previous => self.play_queued(self.at - 1),
        }
    }
    pub fn set_playing(&mut self, on: bool) {
        if self.song().is_none() || on == self.wants {
            return;
        }
        self.position = self.position();
        (self.since, self.wants) = (Instant::now(), on);
        if !on {
            self.playing = false;
        }
        self.out.push(json!({"do": if on { "play" } else { "pause" }}));
    }
    fn skip(&mut self) {
        if self.at + 1 < self.queue.len() {
            self.play_queued(self.at + 1);
        } else {
            self.wants = false;
            self.playing = false;
        }
    }
    pub fn seek(&mut self, to: f32) {
        if self.song().is_some() {
            (self.position, self.since) = (to, Instant::now());
            self.out.retain(|m| m["do"] != "seek");
            self.out.push(json!({"do": "seek", "at": to}));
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
            Message::Ready { signed_in } => {
                self.ready = true;
                // A page that was only slow must not be loaded again.
                if std::mem::take(&mut self.offline) {
                    self.note.clear();
                }
                let changed = signed_in != self.signed_in;
                self.signed_in = signed_in;
                self.set_volume(self.volume);
                if let Some(s) = self.song() {
                    let load = json!({"do": "load", "id": s.id, "at": self.position, "play": self.wants});
                    self.out.retain(|m| m["do"] != "load");
                    self.out.push(load);
                    self.loads = 1;
                }
                // Answers to anything asked of an earlier page are lost, and signing in changes them.
                let asked = self.out.iter().any(|m| m["n"] == self.page().n);
                if changed && matches!(self.page().kind, Kind::Home | Kind::Library) || self.page().load != Load::Done && !asked {
                    self.fetch();
                }
                if let Some((_, id)) = self.radio.take() {
                    self.out.retain(|m| m["what"] != "radio");
                    let n = self.get("radio", &id);
                    self.radio = Some((n, id));
                }
            }
            Message::State { state, id, at, length } => {
                if state == 1 && at > 0.0 {
                    crate::web::played();
                }
                // Reports about the song before the current one are out of date.
                if self.song().is_none_or(|s| s.id != id) {
                    return;
                }
                match state {
                    0 if self.wants => return self.skip(),
                    1 => {
                        self.failures = 0;
                        self.playing = self.wants;
                    }
                    _ => self.playing = false,
                }
                if state == 1 || state == 2 {
                    (self.position, self.since) = (at, Instant::now());
                }
                if length > 0.0 {
                    self.length = length;
                }
            }
            Message::Page { n, page } => {
                if self.radio.as_ref().is_some_and(|r| r.0 == n) {
                    let id = self.radio.take().unwrap_or_default().1;
                    // Still the same song: keep it, and let the rest follow.
                    if self.queue.len() == 1 && self.queue[0].id == id {
                        let rest = page.shelves.into_iter().flat_map(|s| s.items).filter(|i| !i.id.is_empty() && i.id != id);
                        self.queue.extend(rest);
                    }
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
                } else if let Some(p) = self.pages.iter_mut().find(|p| p.n == n) {
                    p.load = Load::Failed(why);
                }
            }
            Message::Error { code } => {
                let title = self.song().map_or(String::new(), |s| s.title.clone());
                self.failures = if code == NOT_SIGNED_IN { 4 } else { self.failures + 1 };
                // One song may be barred from playing here; several in a row is something else.
                if self.failures < 4 {
                    self.skip();
                }
                if self.failures >= 4 || !self.wants {
                    (self.wants, self.playing) = (false, false);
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
                self.note = format!("Can't reach {}. Check the internet connection.", self.service.name());
                self.page_mut().load = Load::Failed(format!("Can't reach {}", self.service.name()));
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
    fn the_queue_plays_on_by_itself() {
        let mut p = ready();
        p.play_list(&[song("a"), song("b")], "a");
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
        p.play_list(&list, "0");
        for _ in 0..6 {
            p.receive(r#"{"type":"error","code":150}"#);
        }
        assert_eq!(p.at, 3);
        assert!(!p.playing && p.note.contains("can't be played"));
    }

    #[test]
    fn spotify_without_an_account_stops_at_once() {
        let mut p = ready();
        p.clear(Service::Spotify);
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        p.play_list(&[song("a"), song("b")], "a");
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
        p.play_list(&[song("a")], "a");
        say(&mut p, 1, "a", 42.0);
        p.stopped();
        p.set_playing(true);
        assert!(p.take_messages().is_empty());
        p.receive(r#"{"type":"ready","signed_in":false}"#);
        let m = p.take_messages().into_iter().find(|m| m["do"] == "load").unwrap();
        assert!(m["at"].as_f64().unwrap() >= 42.0 && m["play"] == true);
    }

    #[test]
    fn the_hidden_page_is_renewed_now_and_then() {
        let mut p = ready();
        let list: Vec<Item> = (0..30).map(|n| song(&n.to_string())).collect();
        p.play_list(&list, "0");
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
}
