//! What the built-in YouTube Music player is doing: the queue, the pages of songs and the messages
//! exchanged with the hidden page (player.html) that makes the sound. Nothing here draws or blocks.
use crate::config::Service;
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
            Kind::Artist(song) => ("artist", song.clone()),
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
        self.added += 1;
        let at = (self.at + self.added).min(self.queue.len());
        self.queue.insert(at, item);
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
    /// Plays a list from one of its songs.
    pub fn play_list(&mut self, items: &[Item], id: &str) {
        self.queue = items.iter().filter(|i| !i.id.is_empty()).cloned().collect();
        self.at = self.queue.iter().position(|i| i.id == id).unwrap_or(0);
        (self.radio, self.added) = (None, 0);
        self.load(0.0);
    }
    pub fn play_queued(&mut self, n: usize) {
        if n < self.queue.len() {
            self.added = if n == self.at + 1 { self.added.saturating_sub(1) } else if n == self.at { self.added } else { 0 };
            self.at = n;
            self.load(0.0);
        }
    }
    fn load(&mut self, at: f32) {
        let Some(id) = self.song().map(|s| s.id.clone()) else { return };
        self.wants = true;
        (self.loaded, self.started) = (true, false);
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
        // What the old page was still asked for gets no answer any more.
        let lost = |n: u32| !self.out.iter().any(|m| m["n"] == n);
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
        if on && self.ready && !self.loaded {
            let length = self.length;
            self.load(self.position);
            self.length = length;
            return;
        }
        (self.since, self.wants) = (Instant::now(), on);
        if !on {
            self.playing = false;
            // Spotify's page gives up a song that is paused before it began, so Play loads it again.
            if self.ready && !self.started && self.service == Service::Spotify {
                self.loaded = false;
                self.out.retain(|m| m["do"] != "load");
            }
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
            if !self.loaded {
                return;
            }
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
                // Presses meant for an earlier page are already part of the state kept here.
                self.out.retain(|m| m["do"] == "get");
                self.set_volume(self.volume);
                // Spotify's page cannot open a song without playing it, so a paused one waits for Play.
                self.loaded = self.wants || self.service != Service::Spotify;
                self.started = false;
                if let Some(s) = self.song().filter(|_| self.loaded) {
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
                self.started |= state == 1 || state == 2;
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
                    // Still the same song: keep it and those added by hand, and let the rest follow.
                    if self.queue.first().is_some_and(|i| i.id == id) {
                        let had: Vec<String> = self.queue.iter().map(|i| i.id.clone()).collect();
                        let rest = page.shelves.into_iter().flat_map(|s| s.items).filter(|i| !i.id.is_empty() && !had.contains(&i.id));
                        self.queue.extend(rest);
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
                } else if let Some(k) = self.saves.iter().position(|s| s.0 == n) {
                    self.saves.remove(k);
                    self.tell(why);
                } else if let Some(c) = self.choice.as_mut().filter(|c| c.n == n) {
                    c.load = Load::Failed(why);
                } else if let Some(p) = self.pages.iter_mut().find(|p| p.n == n) {
                    p.load = Load::Failed(why);
                }
            }
            Message::Error { code } => {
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
        p.play_list(&[song("a"), song("b")], "a");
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
    fn pausing_a_song_that_is_still_loading_starts_nothing_else() {
        let mut p = Player::of(Service::Spotify, 1.0);
        p.receive(r#"{"type":"ready","signed_in":true}"#);
        p.play_list(&[song("a"), song("b")], "a");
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
