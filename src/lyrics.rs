//! Lyrics: fetching from LRCLIB, parsing word timings, and splitting lines into short phrases.
use crate::{config::data_dir, icons};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub icon: Option<&'static str>,
    /// The original word ended in punctuation, a natural place to break a phrase.
    pause: bool,
}

/// A run of words shown together: a full line, or a short phrase of one.
#[derive(Clone, Debug)]
pub struct Line {
    pub words: Vec<Word>,
    pub start: f32,
    pub end: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Song {
    pub lines: Vec<Line>,
    pub phrases: Vec<Line>,
    /// All words in order, for the styles that ignore line breaks.
    pub words: Vec<Word>,
    pub word_sync: bool,
    /// From a recording of a different length, so it may drift.
    pub loose: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Idle,
    Searching,
    Found { word_sync: bool, loose: bool },
    Missing,
    Offline,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f32,
}

#[derive(Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    id: u64,
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f32>,
    has_word_sync: bool,
    synced_lyrics: Option<String>,
    lyricsfile: Option<String>,
}

#[derive(Deserialize)]
struct FileDoc {
    #[serde(default)]
    lines: Vec<FileLine>,
}
#[derive(Deserialize)]
struct FileLine {
    #[serde(default)]
    text: String,
    start_ms: Option<f32>,
    end_ms: Option<f32>,
    #[serde(default)]
    words: Vec<FileWord>,
}
#[derive(Deserialize)]
struct FileWord {
    text: String,
    start_ms: f32,
    end_ms: Option<f32>,
}

fn word(raw: &str, start: f32, end: f32) -> Option<Word> {
    let raw = raw.trim();
    let text = raw.trim_matches(|c: char| ",.;:\"“”()[]♪—–-".contains(c));
    if text.is_empty() {
        return None;
    }
    Some(Word {
        text: text.to_string(),
        start,
        end: end.max(start + 0.05),
        icon: icons::for_word(text),
        pause: raw.ends_with([',', '.', ';', ':', '?', '!', ')']),
    })
}

/// Spreads a line's words over its duration, longer words getting more time.
fn spread(text: &str, start: f32, next: f32) -> Vec<Word> {
    let weight = |w: &str| w.chars().count() as f32 + 2.0;
    let total: f32 = text.split_whitespace().map(weight).sum();
    // Sung lines rarely run slower than this; without the cap, words before a solo would crawl.
    let span = (next - start).min(total * 0.13 + 0.4).max(0.2);
    let mut at = start;
    text.split_whitespace()
        .filter_map(|w| {
            let s = at;
            at += span * weight(w) / total;
            word(w, s, at)
        })
        .collect()
}

impl Song {
    /// Whether a line is being sung at `t`, rather than an intro, a break or the ending.
    pub fn singing(&self, t: f32) -> bool {
        self.lines.iter().any(|l| l.start <= t && t < l.end)
    }

    fn build(lines: Vec<Vec<Word>>, word_sync: bool) -> Option<Song> {
        let lines: Vec<Line> = lines.into_iter().filter(|w| !w.is_empty()).map(Line::new).collect();
        if lines.is_empty() {
            return None;
        }
        let phrases = lines.iter().flat_map(split_phrases).collect();
        let words = lines.iter().flat_map(|l| l.words.iter().cloned()).collect();
        Some(Song { lines, phrases, words, word_sync, loose: false })
    }

    /// Keeps this song's line starts but takes the rhythm inside each line from another recording,
    /// such as the album version when a music video only has line timings.
    fn borrow_words(self, donor: &Song) -> Song {
        let stem = |w: &Word| simplify(&w.text).chars().take(3).collect::<String>();
        let same = |a: &Line, b: &Line| {
            let hits = a.words.iter().zip(&b.words).filter(|(x, y)| stem(x) == stem(y)).count();
            a.words.len() == b.words.len() && hits * 10 >= a.words.len() * 6
        };
        let (mut from, mut hits) = (0, 0);
        let mut lines: Vec<Vec<Word>> = self.lines.iter().map(|l| l.words.clone()).collect();
        for (i, l) in self.lines.iter().enumerate() {
            let Some(j) = (from..donor.lines.len().min(from + 8)).find(|&j| same(l, &donor.lines[j])) else { continue };
            from = j + 1;
            let d = &donor.lines[j];
            let next = self.lines.get(i + 1).map_or(f32::MAX, |n| n.start);
            let shift = l.start - d.start;
            // Never run into the next line.
            let squeeze = ((next - l.start) / (d.end - d.start)).min(1.0);
            if squeeze < 0.5 {
                continue;
            }
            for (w, r) in lines[i].iter_mut().zip(&d.words) {
                w.start = d.start + (r.start - d.start) * squeeze + shift;
                w.end = d.start + (r.end - d.start) * squeeze + shift;
            }
            hits += 1;
        }
        let sync = hits * 2 >= lines.len();
        Song::build(lines, sync).unwrap_or(self)
    }

    /// LRCLIB's YAML "lyricsfile", which carries per-word start times.
    pub fn from_lyricsfile(yaml: &str) -> Option<Song> {
        let doc: FileDoc = serde_yaml_ng::from_str(yaml).ok()?;
        let mut synced = 0;
        let mut out = Vec::new();
        for (i, l) in doc.lines.iter().enumerate() {
            let Some(start) = l.start_ms.or(l.words.first().map(|w| w.start_ms)) else { continue };
            let next = doc.lines.get(i + 1).and_then(|n| n.start_ms);
            let end = l.end_ms.or(next).unwrap_or(start + 4000.0);
            if l.words.is_empty() {
                out.push(spread(&l.text, start / 1000.0, end / 1000.0));
                continue;
            }
            synced += 1;
            // Entries can be syllables: only a trailing space ends a word.
            let mut words = Vec::new();
            let mut acc = String::new();
            let mut from = start;
            for (j, w) in l.words.iter().enumerate() {
                if acc.is_empty() {
                    from = w.start_ms;
                }
                acc.push_str(&w.text);
                let following = l.words.get(j + 1);
                if following.is_none_or(|n| w.text.ends_with(' ') || n.text.starts_with(' ')) {
                    let to = w.end_ms.or(following.map(|n| n.start_ms)).unwrap_or(end);
                    words.extend(word(&acc, from / 1000.0, to / 1000.0));
                    acc.clear();
                }
            }
            out.push(words);
        }
        Song::build(out, synced > 0)
    }

    /// Plain LRC (`[mm:ss.xx] text`), with word times estimated from word length.
    pub fn from_lrc(lrc: &str) -> Option<Song> {
        let mut rows: Vec<(f32, &str)> = Vec::new();
        for row in lrc.lines() {
            let mut rest = row.trim();
            let mut times = Vec::new();
            while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
                if let Some(t) = tag.split_once(':').and_then(|(m, s)| {
                    Some(m.parse::<f32>().ok()? * 60.0 + s.parse::<f32>().ok()?)
                }) {
                    times.push(t);
                }
                rest = after.trim_start();
            }
            rows.extend(times.into_iter().map(|t| (t, rest)));
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let lines = (0..rows.len())
            .map(|i| spread(rows[i].1, rows[i].0, rows.get(i + 1).map_or(rows[i].0 + 5.0, |r| r.0)))
            .collect();
        Song::build(lines, false)
    }

    /// Built-in lines so styles can be previewed with nothing playing. Loops every `DEMO_LEN`.
    pub fn demo() -> Song {
        Song::from_lrc(
            "[00:00.40]Quiet street, the city sleeps\n[00:03.30]Radio on and the lights down low\n\
             [00:06.90]Hold the moon in your open hand\n[00:10.20]Drive until the morning comes\n\
             [00:13.40]Every star is a window glowing\n[00:16.80]Every road is a song we know",
        )
        .unwrap()
    }
}
pub const DEMO_LEN: f32 = 20.5;

impl Line {
    fn new(words: Vec<Word>) -> Line {
        Line { start: words[0].start, end: words[words.len() - 1].end, words }
    }
}

/// Two or three words at a time, breaking at punctuation and pauses.
fn split_phrases(line: &Line) -> Vec<Line> {
    let mut out: Vec<Vec<Word>> = vec![vec![]];
    let mut len = 0;
    for w in &line.words {
        let cur = out.last().unwrap();
        let n = w.text.chars().count();
        if let Some(prev) = cur.last()
            && (cur.len() >= 3 || len + n > 15 || w.start - prev.end > 0.6 || (prev.pause && cur.len() > 1))
        {
            out.push(vec![]);
            len = 0;
        }
        len += n + 1;
        out.last_mut().unwrap().push(w.clone());
    }
    out.into_iter().filter(|w| !w.is_empty()).map(Line::new).collect()
}

/// Strips what players and video titles add: "(Official Video)", "- Remastered 2011", "feat. X".
pub fn clean_title(s: &str) -> String {
    let mut s = s.to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut from = 0;
        while let Some(a) = s[from..].find(open).map(|a| a + from) {
            let Some(b) = s[a..].find(close).map(|b| a + b) else { break };
            let inner = s[a..b].to_lowercase();
            let noise = ["official", "video", "audio", "lyric", "remaster", "feat", "ft.", "visuali", "hd", "4k", "with "];
            if noise.iter().any(|n| inner.contains(n)) || inner[1..].starts_with("from ") {
                s.replace_range(a..b + close.len_utf8(), "");
                from = a;
            } else {
                from = b;
            }
        }
    }
    if let Some((head, tail)) = s.split_once(" - ") {
        let t = tail.to_lowercase();
        if ["remaster", "radio edit", "single version", "live"].iter().any(|n| t.contains(n)) {
            s = head.to_string();
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Turns what a player reports into something searchable.
pub fn normalize(t: &Track) -> Track {
    let mut t = t.clone();
    // Apple Music for Windows reports "Artist — Album" as the artist.
    if let Some((a, b)) = t.artist.clone().split_once(" — ") {
        t.artist = a.to_string();
        if t.album.is_empty() {
            t.album = b.to_string();
        }
    }
    t.artist = t.artist.trim_end_matches(" - Topic").trim_end_matches("VEVO").trim().to_string();
    t.title = clean_title(&t.title);
    // Browsers: "Artist - Title" as the title, channel name as the artist.
    if t.album.is_empty()
        && let Some((a, b)) = t.title.clone().split_once(" - ")
    {
        t.artist = a.trim().to_string();
        t.title = b.trim().to_string();
    }
    t
}

pub fn simplify(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

pub fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent(concat!("nightrust/", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// What is kept on disk for a track.
#[derive(Deserialize, Serialize)]
struct Cached {
    base: Record,
    /// Another recording of the song whose word timings are borrowed.
    donor: Option<Record>,
    loose: bool,
}

impl Cached {
    fn song(&self) -> Option<Song> {
        let mut song = parse(&self.base)?;
        if !song.word_sync
            && let Some(donor) = self.donor.as_ref().and_then(parse)
        {
            song = song.borrow_words(&donor);
        }
        song.loose = self.loose;
        Some(song)
    }
}

fn parse(r: &Record) -> Option<Song> {
    let file = r.lyricsfile.as_deref().and_then(Song::from_lyricsfile);
    file.or_else(|| r.synced_lyrics.as_deref().and_then(Song::from_lrc))
}

/// "A & B", "A, B", "A feat. B" -> "A".
pub fn main_artist(s: &str) -> &str {
    let cut = [" & ", ", ", " feat", " ft.", " x ", " и ", " and "].iter().filter_map(|sep| s.find(sep)).min();
    s[..cut.unwrap_or(s.len())].trim()
}

/// Same length, give or take different fades and silence.
pub const CLOSE: f32 = 6.0;
/// Beyond this it is not the same song at all, or an advert is playing.
const LOOSE: f32 = 40.0;

/// Blocking lookup. `Err` means the network failed, `Ok(None)` that there are no synced lyrics.
pub fn fetch(raw: &Track) -> Result<Option<Song>, String> {
    let t = normalize(raw);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (simplify(&t.title), simplify(&t.artist), t.duration.round() as i64).hash(&mut h);
    let dir = data_dir().join("lyrics");
    let cache = dir.join(format!("{:016x}-2.json", h.finish()));
    if let Ok(s) = std::fs::read_to_string(&cache)
        && let Some(song) = serde_json::from_str::<Cached>(&s).ok().and_then(|c| c.song())
    {
        return Ok(Some(song));
    }
    let agent = agent();
    let get = |path: &str, query: &[(&str, &str)]| -> Result<Option<String>, String> {
        let req = agent.get(format!("https://lrclib.net/api/{path}")).query_pairs(query.iter().copied());
        match req.call() {
            Ok(mut r) => r.body_mut().read_to_string().map(Some).map_err(|e| e.to_string()),
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    };
    let keep = |c: Cached| {
        let song = c.song()?;
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&cache, serde_json::to_string(&c).unwrap_or_default());
        Some(song)
    };
    // Search results can leave out the word timings.
    let full = |r: Record| -> Record {
        if r.lyricsfile.is_some() {
            return r;
        }
        let more = get(&format!("get/{}", r.id), &[]).ok().flatten();
        more.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(r)
    };

    let dur = format!("{}", t.duration.round() as i64);
    let mut exact = vec![("track_name", t.title.as_str()), ("artist_name", t.artist.as_str())];
    if t.duration > 1.0 {
        exact.push(("duration", &dur));
    }
    let exact: Option<Record> = get("get", &exact)?.and_then(|s| serde_json::from_str(&s).ok());
    let exact = exact.filter(|r| parse(r).is_some());
    if exact.as_ref().and_then(parse).is_some_and(|s| s.word_sync) {
        return Ok(exact.and_then(|base| keep(Cached { base, donor: None, loose: false })));
    }

    let (title, artist) = (simplify(&t.title), simplify(&t.artist));
    let near = |a: &Option<String>, b: &str| {
        let a = simplify(a.as_deref().unwrap_or(""));
        !a.is_empty() && !b.is_empty() && (a.contains(b) || b.contains(&a))
    };
    let off = |r: &Record| if t.duration > 1.0 { (r.duration.unwrap_or(0.0) - t.duration).abs() } else { 0.0 };
    let mut found: Vec<Record> = Vec::new();
    let lead = main_artist(&t.artist);
    for name in [t.artist.as_str(), lead] {
        let body = match get("search", &[("track_name", &t.title), ("artist_name", name)]) {
            Ok(b) => b.unwrap_or_default(),
            // Good line timings in hand beat retrying for better ones.
            Err(_) if exact.is_some() => String::new(),
            Err(e) => return Err(e),
        };
        found = serde_json::from_str::<Vec<Record>>(&body).unwrap_or_default();
        found.retain(|r| {
            (r.synced_lyrics.is_some() || r.lyricsfile.is_some())
                && near(&r.track_name, &title)
                && near(&r.artist_name, &artist)
                && off(r) < LOOSE
        });
        if !found.is_empty() || name == lead {
            break;
        }
    }
    found.sort_by(|a, b| off(a).total_cmp(&off(b)));

    let words = |r: &Record| r.has_word_sync || r.lyricsfile.is_some();
    let (base, loose) = if let Some(r) = exact {
        (r, false)
    } else if let Some(i) = found.iter().position(|r| off(r) < CLOSE && words(r)) {
        (full(found.remove(i)), false)
    } else if found.first().is_some_and(|r| off(r) < CLOSE) {
        (full(found.remove(0)), false)
    } else if let Some(i) = found.iter().position(words).or((!found.is_empty()).then_some(0)) {
        (full(found.remove(i)), true)
    } else {
        return Ok(None);
    };
    let donor = if parse(&base).is_some_and(|s| s.word_sync) {
        None
    } else {
        found.iter().position(words).map(|i| full(found.remove(i)))
    };
    Ok(keep(Cached { base, donor, loose }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyricsfile_words_and_syllables() {
        let y = "version: '1.0'\nlines:\n- text: Hello sleepin'\n  start_ms: 1000\n  end_ms: 3000\n  words:\n  - text: 'Hel'\n    start_ms: 1000\n  - text: 'lo, '\n    start_ms: 1200\n  - text: 'sleepin'''\n    start_ms: 2000\n";
        let s = Song::from_lyricsfile(y).unwrap();
        assert!(s.word_sync);
        assert_eq!(s.words.len(), 2);
        assert_eq!(s.words[0].text, "Hello");
        assert_eq!((s.words[0].start, s.words[0].end), (1.0, 2.0));
        assert_eq!(s.words[1].end, 3.0);
    }

    #[test]
    fn lrc_is_ordered_and_skips_music_notes() {
        let s = Song::from_lrc("[ar:x]\n[00:10.00] two words\n[00:05.50][00:20.00] ♪\n[01:00.00]last").unwrap();
        assert_eq!(s.lines.len(), 2);
        assert_eq!(s.lines[1].start, 60.0);
        assert!(s.words.windows(2).all(|w| w[0].start < w[1].start));
    }

    #[test]
    fn borrows_rhythm_but_keeps_line_starts() {
        let video = Song::from_lrc("[00:20.00]Losing sleep\n[00:25.00]only here\n[00:30.00]Counting stars").unwrap();
        let y = "lines:\n- text: Losin' sleep\n  start_ms: 1000\n  end_ms: 4000\n  words:\n  - text: 'Losin'' '\n    start_ms: 1000\n  - text: sleep\n    start_ms: 3000\n- text: Countin' stars\n  start_ms: 6000\n  end_ms: 8000\n  words:\n  - text: 'Countin'' '\n    start_ms: 6000\n  - text: stars\n    start_ms: 7500\n";
        let s = video.borrow_words(&Song::from_lyricsfile(y).unwrap());
        assert!(s.word_sync);
        assert_eq!((s.words[0].text.as_str(), s.words[0].start, s.words[1].start), ("Losing", 20.0, 22.0));
        assert_eq!((s.lines[2].start, s.lines[2].words[1].start), (30.0, 31.5));
    }

    #[test]
    fn artists() {
        assert_eq!(main_artist("Calvin Harris & Dua Lipa"), "Calvin Harris");
        assert_eq!(main_artist("Drake, 21 Savage"), "Drake");
        assert_eq!(main_artist("OneRepublic"), "OneRepublic");
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("Song (Official Video) [HD]"), "Song");
        assert_eq!(clean_title("Song (From “Top Gun: Maverick”)"), "Song");
        assert_eq!(clean_title("Song (Part 2)"), "Song (Part 2)");
        assert_eq!(clean_title("Song - Remastered 2011"), "Song");
        let t = normalize(&Track { title: "A - B (Lyrics)".into(), artist: "chan".into(), ..Default::default() });
        assert_eq!((t.artist.as_str(), t.title.as_str()), ("A", "B"));
    }

    #[test]
    fn icon_stems() {
        assert_eq!(icons::for_word("Losin'"), Some("❌"));
        assert_eq!(icons::for_word("stars"), Some("⭐"));
        assert_eq!(icons::for_word("the"), None);
    }

    /// Needs the network: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn finds_real_songs() {
        let tracks = [
            ("I Ain’t Worried (From “Top Gun: Maverick”)", "OneRepublic", 154.0),
            ("Counting Stars", "OneRepublic", 283.0),
            ("Blinding Lights", "The Weeknd", 200.0),
            ("One Kiss (with Dua Lipa)", "Calvin Harris & Dua Lipa", 215.0),
            ("The Weeknd - Save Your Tears (Official Music Video)", "TheWeekndVEVO", 249.0),
            ("Bohemian Rhapsody - Remastered 2011", "Queen", 354.0),
        ];
        let found: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = tracks
                .iter()
                .map(|(title, artist, duration)| {
                    let t = Track { title: title.to_string(), artist: artist.to_string(), duration: *duration, ..Default::default() };
                    s.spawn(move || fetch(&t))
                })
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        for (t, r) in tracks.iter().zip(&found) {
            println!("{} -> {:?}", t.0, r.as_ref().map(|s| s.as_ref().map(|s| (s.lines.len(), s.word_sync, s.loose))));
        }
        assert!(found.iter().all(|r| matches!(r, Ok(Some(_)))));
    }
}
