//! Lyrics: fetching from LRCLIB, with NetEase as a backup for word timings, parsing word timings, and splitting lines into short phrases.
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
    /// Follows the word before it without a space, as in Chinese, Japanese and Thai.
    pub glued: bool,
}

/// A run of words shown together: a full line, or a short phrase of one.
#[derive(Clone, Debug)]
pub struct Line {
    pub words: Vec<Word>,
    pub start: f32,
    pub end: f32,
    /// Reads from right to left, as in Arabic and Hebrew.
    pub rtl: bool,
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
    /// NetEase's word timings.
    yrc: Option<String>,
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
    let text = raw.trim_matches(|c: char| ",.;:\"“”„«»()[]♪—–-،؛۔。、，．；：（）「」『』【】《》〈〉・…।॥".contains(c));
    let text = text.trim_matches(is_mark);
    if text.is_empty() {
        return None;
    }
    // A "?" or "!" at the edge would jump to the wrong side without these marks.
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_punctuation());
    let shown = if direction(text) == Some(true) && (edge(text.chars().next()) || edge(text.chars().last())) {
        format!("\u{200F}{text}\u{200F}")
    } else {
        text.to_string()
    };
    Some(Word {
        text: shown,
        start,
        end: end.max(start + 0.05),
        icon: icons::for_word(text),
        pause: raw.trim_end_matches(is_mark).ends_with(PAUSES),
        glued: false,
    })
}

const PAUSES: [char; 24] = [
    ',', '.', ';', ':', '?', '!', ')', '،', '؛', '؟', '۔', '。', '、', '，', '．', '；', '：', '？', '！', '）', '」', '』', '…', '।',
];

/// Invisible marks that only steer the direction of text.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// Whether a text runs right to left, by its first letter; None when it has no letters.
pub fn direction(s: &str) -> Option<bool> {
    s.chars().find(|c| c.is_alphabetic()).map(|c| {
        matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
    })
}

/// Chinese and Japanese characters, which are about twice as wide as Latin letters.
fn wide(c: char) -> bool {
    matches!(c as u32, 0x3005..=0x3007 | 0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF
        | 0xFF66..=0xFF9F | 0x20000..=0x3FFFF)
}

/// Scripts written without spaces between words.
fn unspaced(c: char) -> bool {
    // Thai and Lao; Burmese; Khmer.
    wide(c) || matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0xA9E0..=0xA9FF | 0xAA60..=0xAA7F | 0x1780..=0x17FF)
}

fn width(s: &str) -> usize {
    s.chars().map(|c| if wide(c) { 2 } else { 1 }).sum()
}

/// The words of a text sung from `start` to `end`. Only scripts without spaces give more than one.
fn words_of(raw: &str, start: f32, end: f32, glued: bool) -> Vec<Word> {
    if !raw.chars().any(unspaced) {
        return word(raw, start, end).map(|w| Word { glued, ..w }).into_iter().collect();
    }
    let cuts: Vec<usize> = icu_segmenter::WordSegmenter::new_dictionary(Default::default()).segment_str(raw).collect();
    let total = raw.chars().count().max(1) as f32;
    let (mut out, mut at, mut glued) = (Vec::<Word>::new(), start, glued);
    for c in cuts.windows(2) {
        let piece = &raw[c[0]..c[1]];
        let to = at + (end - at.min(end)).min((end - start) * piece.chars().count() as f32 / total);
        if piece.trim().is_empty() {
            glued = false;
        } else if let Some(w) = word(piece, at, to).filter(|w| w.text.chars().any(char::is_alphanumeric)) {
            out.push(Word { glued, ..w });
            glued = true;
        } else if let Some(last) = out.last_mut() {
            // Punctuation of its own: "?" and "!" stay with the word before.
            last.pause |= piece.ends_with(PAUSES);
            if piece.chars().all(|c| "?!？！~～".contains(c)) {
                last.text.push_str(piece);
            }
        }
        at = to;
    }
    out
}

/// The order words stand in from left to right. In a line of one direction, runs of the other
/// keep their own order, as in an Arabic line quoting English.
pub fn visual_order(words: &[Word], rtl: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..words.len()).collect();
    let other = |i: usize| direction(&words[i].text).is_some_and(|d| d != rtl);
    let mut i = 0;
    while i < words.len() {
        let from = i;
        while i < words.len() && other(i) {
            i += 1;
        }
        order[from..i].reverse();
        i += (i == from) as usize;
    }
    if rtl {
        order.reverse();
    }
    order
}

/// The timed pieces of one yrc row. Brackets that are part of the lyrics stay in the text.
fn yrc_words(row: &str) -> Vec<FileWord> {
    let mut out: Vec<FileWord> = Vec::new();
    let mut rest = row;
    while let Some(c) = rest.chars().next() {
        let tag = rest.strip_prefix('(').and_then(|r| r.split_once(')')).and_then(|(tag, after)| {
            let n: Vec<f32> = tag.split(',').map(|n| n.parse().ok()).collect::<Option<_>>()?;
            (n.len() == 3).then(|| (n[0], n[1], after))
        });
        if let Some((start, length, after)) = tag {
            out.push(FileWord { text: String::new(), start_ms: start, end_ms: Some(start + length) });
            rest = after;
        } else {
            if let Some(w) = out.last_mut() {
                w.text.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Drops readings written after Japanese characters, as in "苦（にが）い", which are not sung twice.
fn without_readings(words: Vec<FileWord>) -> Vec<FileWord> {
    let kana = |c: char| matches!(c as u32, 0x3040..=0x30FF);
    let mut out: Vec<FileWord> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let after_kanji = out.last().and_then(|w| w.text.chars().last()).is_some_and(|c| wide(c) && !kana(c));
        if after_kanji && words[i].text.starts_with('（')
            && let Some(n) = words[i..].iter().position(|w| w.text.ends_with('）'))
            && words[i..=i + n].iter().flat_map(|w| w.text.chars()).all(|c| kana(c) || "（）".contains(c))
        {
            i += n + 1;
            continue;
        }
        let w = &words[i];
        out.push(FileWord { text: w.text.clone(), start_ms: w.start_ms, end_ms: w.end_ms });
        i += 1;
    }
    out
}

/// Spreads a line's words over its duration, longer words getting more time.
fn spread(text: &str, start: f32, next: f32) -> Vec<Word> {
    let weight = |w: &str| width(w) as f32 + 2.0;
    let total: f32 = text.split_whitespace().map(weight).sum();
    // Sung lines rarely run slower than this; without the cap, words before a solo would crawl.
    let span = (next - start).min(total * 0.13 + 0.4).max(0.2);
    let mut at = start;
    text.split_whitespace()
        .flat_map(|w| {
            let s = at;
            at += span * weight(w) / total;
            words_of(w, s, at, false)
        })
        .collect()
}

impl Song {
    /// Whether a line is being sung at `t`, rather than an intro, a break or the ending.
    pub fn singing(&self, t: f32) -> bool {
        self.lines.iter().any(|l| l.start <= t && t < l.end)
    }

    fn build(mut lines: Vec<Vec<Word>>, word_sync: bool) -> Option<Song> {
        // Damaged files can hold times that are no number or years away.
        let sound = |t: f32| t.abs() < 1e6;
        lines.iter_mut().for_each(|l| l.retain(|w| sound(w.start) && sound(w.end)));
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
        Song::from_doc(serde_yaml_ng::from_str(yaml).ok()?)
    }

    /// NetEase's "yrc": `[start,length](start,length,0)word (start,length,0)word`, in milliseconds.
    pub fn from_yrc(yrc: &str) -> Option<Song> {
        // Credits come as JSON rows, which have no such start, or as "作词 : name".
        let credit = |s: &str| {
            let head = s.split([':', '：']).next().unwrap_or("").trim();
            head.len() < s.trim().len() && ["作词", "作曲", "编曲", "制作人", "作詞", "編曲"].contains(&head)
        };
        let lines = yrc.lines().filter_map(|row| {
            let (head, rest) = row.trim().strip_prefix('[')?.split_once(']')?;
            let (start, length) = head.split_once(',')?;
            let (start, length) = (start.parse::<f32>().ok()?, length.parse::<f32>().ok()?);
            let words = without_readings(yrc_words(rest));
            let text: String = words.iter().map(|w| w.text.as_str()).collect();
            (!words.is_empty() && !credit(&text))
                .then_some(FileLine { text, start_ms: Some(start), end_ms: Some(start + length), words })
        });
        Song::from_doc(FileDoc { lines: lines.collect() })
    }

    fn from_doc(doc: FileDoc) -> Option<Song> {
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
            let mut glued = false;
            for (j, w) in l.words.iter().enumerate() {
                if acc.is_empty() {
                    from = w.start_ms;
                }
                acc.push_str(&w.text);
                let following = l.words.get(j + 1);
                let space = following.is_none_or(|n| w.text.ends_with(char::is_whitespace) || n.text.starts_with(char::is_whitespace));
                // Without spaces every entry is a word, so its timing is kept.
                let cut = following.is_some_and(|n| {
                    w.text.chars().last().is_some_and(unspaced) && n.text.chars().next().is_some_and(unspaced)
                });
                if space || cut {
                    let to = w.end_ms.or(following.map(|n| n.start_ms)).unwrap_or(end);
                    words.extend(words_of(&acc, from / 1000.0, to / 1000.0, glued));
                    glued = !space;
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
        let rtl = words.iter().find_map(|w| direction(&w.text)).unwrap_or(false);
        Line { start: words[0].start, end: words[words.len() - 1].end, rtl, words }
    }
}

/// Two or three words at a time, breaking at punctuation and pauses.
fn split_phrases(line: &Line) -> Vec<Line> {
    let mut out: Vec<Vec<Word>> = vec![vec![]];
    let mut len = 0;
    for w in &line.words {
        let cur = out.last().unwrap();
        let n = width(&w.text);
        if let Some(prev) = cur.last()
            && ((cur.len() >= 3 && !w.glued) || len + n > 15 || w.start - prev.end > 0.6 || (prev.pause && cur.len() > 1))
        {
            out.push(vec![]);
            len = 0;
        }
        len += n + 1;
        out.last_mut().unwrap().push(w.clone());
    }
    out.into_iter().filter(|w| !w.is_empty()).map(|w| Line { rtl: line.rtl, ..Line::new(w) }).collect()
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
    // Android's certificates cannot be reached from Rust, so the phone app brings its own list.
    let (provider, roots) = if cfg!(windows) {
        (TlsProvider::NativeTls, RootCerts::PlatformVerifier)
    } else {
        (TlsProvider::Rustls, RootCerts::WebPki)
    };
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent(concat!("nightrust/", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().provider(provider).root_certs(roots).build())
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
    /// NetEase has been asked for word timings too.
    #[serde(default)]
    asked: bool,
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
    file.or_else(|| r.yrc.as_deref().and_then(Song::from_yrc)).or_else(|| r.synced_lyrics.as_deref().and_then(Song::from_lrc))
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

#[derive(Deserialize)]
struct NetSearch {
    result: Option<NetResult>,
}
#[derive(Deserialize)]
struct NetResult {
    #[serde(default)]
    songs: Vec<NetSong>,
}
#[derive(Deserialize)]
struct NetSong {
    id: u64,
    name: String,
    #[serde(default)]
    artists: Vec<NetArtist>,
    /// In milliseconds.
    #[serde(default)]
    duration: f32,
}
#[derive(Deserialize)]
struct NetArtist {
    #[serde(default)]
    name: String,
}
#[derive(Deserialize)]
struct NetLyrics {
    yrc: Option<NetText>,
}
#[derive(Deserialize)]
struct NetText {
    lyric: Option<String>,
}

/// The songs of a NetEase search that are this track, the closest in length first.
fn same_songs(found: Vec<NetSong>, t: &Track) -> Vec<Record> {
    let (title, artist) = (simplify(&t.title), simplify(main_artist(&t.artist)));
    let off = |s: &NetSong| if t.duration > 1.0 { (s.duration / 1000.0 - t.duration).abs() } else { 0.0 };
    let by = |s: &NetSong| {
        s.artists.iter().any(|a| {
            let a = simplify(&a.name);
            !a.is_empty() && !artist.is_empty() && (a.contains(&artist) || artist.contains(&a))
        })
    };
    let same = |s: &NetSong| !title.is_empty() && simplify(&clean_title(&s.name)) == title && off(s) < CLOSE;
    let (mut found, others): (Vec<NetSong>, Vec<NetSong>) = found.into_iter().filter(same).partition(by);
    // The artist may be listed in another script; then the length must tell. Covers look the same,
    // so this is only for when nothing carries the artist's name.
    if found.is_empty() && t.duration > 1.0 {
        let script = |s: &NetSong| off(s) < 2.0 && s.artists.iter().all(|a| a.name.is_ascii() != t.artist.is_ascii());
        found = others.into_iter().filter(script).collect();
    }
    found.sort_by(|a, b| off(a).total_cmp(&off(b)));
    let record = |s: NetSong| Record {
        id: s.id,
        artist_name: s.artists.into_iter().next().map(|a| a.name),
        track_name: Some(s.name),
        duration: Some(s.duration / 1000.0),
        ..Default::default()
    };
    found.into_iter().map(record).collect()
}

/// Word timings from NetEase Cloud Music. `Err` means it could not be reached.
fn netease(agent: &ureq::Agent, t: &Track) -> Result<Option<Record>, String> {
    let get = |path: &str, query: &[(&str, &str)]| -> Result<String, String> {
        // Lyrics timed by line may be waiting to be shown, so it gets little time.
        let req = agent.get(format!("https://music.163.com/api/{path}")).query_pairs(query.iter().copied());
        let mut r = req.config().timeout_global(Some(Duration::from_secs(4))).build().call().map_err(|e| e.to_string())?;
        r.body_mut().read_to_string().map_err(|e| e.to_string())
    };
    let words = format!("{} {}", t.title, main_artist(&t.artist));
    let body = get("search/get", &[("s", &words), ("type", "1"), ("limit", "10"), ("offset", "0")])?;
    let found: NetSearch = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    for mut r in same_songs(found.result.map(|r| r.songs).unwrap_or_default(), t).into_iter().take(3) {
        let id = r.id.to_string();
        let body = get("song/lyric/v1", &[("id", &id), ("cp", "false"), ("lv", "0"), ("kv", "0"), ("tv", "0"), ("rv", "0"), ("yv", "0"), ("ytv", "0"), ("yrv", "0")])?;
        r.yrc = serde_json::from_str::<NetLyrics>(&body).map_err(|e| e.to_string())?.yrc.and_then(|y| y.lyric);
        if parse(&r).is_some_and(|s| s.word_sync) {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

/// Adds NetEase's word timings to what LRCLIB had, keeping LRCLIB's text and line starts if they fit.
fn with_words(had: Option<Cached>, net: Record, duration: f32) -> Cached {
    let alone = |base| Cached { base, donor: None, loose: false, asked: true };
    let Some(had) = had.filter(|c| !c.loose) else { return alone(net) };
    let same_length = duration <= 1.0 || (net.duration.unwrap_or(0.0) - duration).abs() < 2.0;
    let mixed = Cached { donor: Some(net), asked: true, ..had };
    match mixed {
        Cached { donor: Some(net), .. } if same_length && !parse(&mixed.base).zip(parse(&net)).is_some_and(|(b, d)| b.borrow_words(&d).word_sync) => alone(net),
        mixed => mixed,
    }
}

/// Blocking lookup. `Err` means the network failed, `Ok(None)` that there are no synced lyrics.
pub fn fetch(raw: &Track) -> Result<Option<Song>, String> {
    let t = normalize(raw);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (simplify(&t.title), simplify(&t.artist), t.duration.round() as i64).hash(&mut h);
    let cache = data_dir().join("lyrics").join(format!("{:016x}-2.json", h.finish()));
    let mut kept = None;
    if let Ok(s) = std::fs::read_to_string(&cache)
        && let Ok(c) = serde_json::from_str::<Cached>(&s)
        && let Some(song) = c.song()
    {
        if c.asked || song.word_sync {
            return Ok(Some(song));
        }
        kept = Some(c);
    }
    let agent = agent();
    let had = match kept {
        Some(c) => Ok(Some(c)),
        None => lrclib(&agent, &t),
    };
    if let Ok(Some(c)) = &had
        && c.song().is_some_and(|s| s.word_sync)
    {
        return Ok(keep(&cache, c));
    }
    match (had, netease(&agent, &t)) {
        (had, Ok(Some(net))) => Ok(keep(&cache, &with_words(had.ok().flatten(), net, t.duration))),
        // Unreachable: asked again the next time the song plays.
        (Ok(Some(c)), net) => Ok(keep(&cache, &Cached { asked: net.is_ok(), ..c })),
        (Ok(None), _) => Ok(None),
        (Err(e), _) => Err(e),
    }
}

/// Saves what was found for a track, so it is looked up once.
fn keep(cache: &std::path::Path, c: &Cached) -> Option<Song> {
    let song = c.song()?;
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(cache, serde_json::to_string(c).unwrap_or_default());
    Some(song)
}

fn lrclib(agent: &ureq::Agent, t: &Track) -> Result<Option<Cached>, String> {
    let get = |path: &str, query: &[(&str, &str)]| -> Result<Option<String>, String> {
        let req = agent.get(format!("https://lrclib.net/api/{path}")).query_pairs(query.iter().copied());
        match req.call() {
            Ok(mut r) => r.body_mut().read_to_string().map(Some).map_err(|e| e.to_string()),
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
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
        return Ok(exact.map(|base| Cached { base, donor: None, loose: false, asked: false }));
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

    // Artists are often listed in another script ("宇多田ヒカル"), so the title and length must do.
    if exact.is_none() && found.is_empty() && t.duration > 1.0 {
        let body = get("search", &[("track_name", &t.title)]).ok().flatten().unwrap_or_default();
        found = serde_json::from_str::<Vec<Record>>(&body).unwrap_or_default();
        found.retain(|r| {
            let name = r.artist_name.as_deref().unwrap_or("");
            (r.synced_lyrics.is_some() || r.lyricsfile.is_some())
                && !title.is_empty()
                && simplify(r.track_name.as_deref().unwrap_or("")) == title
                && name.is_ascii() != t.artist.is_ascii()
                && off(r) < 2.0
        });
        found.sort_by(|a, b| off(a).total_cmp(&off(b)));
    }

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
    Ok(Some(Cached { base, donor, loose, asked: false }))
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
    fn netease_words_without_credits_and_readings() {
        let y = "{\"t\":0,\"c\":[{\"tx\":\"作词: \"},{\"tx\":\"A\"}]}\n[0,1000](0,1000,0) 作曲 : A\n\n[1000,3000](1000,500,0)Lately(1500,0,0), (1500,900,0)(I've (2400,600,0)been)\n[5000,2000](5000,500,0)苦(5500,50,0)（(5550,50,0)に(5600,50,0)が(5650,50,0)）(5700,500,0)い(6200,800,0)星";
        let s = Song::from_yrc(y).unwrap();
        assert!(s.word_sync);
        assert_eq!(s.lines.len(), 2);
        assert_eq!(texts(&s.lines[0]), ["Lately", "I've", "been"]);
        assert_eq!(s.lines[0].words.iter().map(|w| w.start).collect::<Vec<_>>(), [1.0, 1.5, 2.4]);
        assert_eq!(texts(&s.lines[1]).concat(), "苦い星");
        assert!(Song::from_yrc("").is_none() && Song::from_yrc("[x](1,2)a\n[1,2]b").is_none());
    }

    #[test]
    fn netease_search_keeps_only_the_same_song() {
        let song = |id, name: &str, by: &str, s: f32| NetSong { id, name: name.into(), artists: vec![NetArtist { name: by.into() }], duration: s * 1000.0 };
        let t = |artist: &str| Track { title: "First Love".into(), artist: artist.into(), duration: 258.0, ..Default::default() };
        let found = || vec![
            song(1, "First Love", "宇多田ヒカル", 262.0),
            song(2, "First Love", "宇多田ヒカル", 257.9),
            song(3, "First Love (Strings Mix)", "宇多田ヒカル", 258.0),
            song(4, "First Love", "Somebody", 258.0),
            song(5, "First Love", "宇多田ヒカル", 290.0),
        ];
        let ids = |artist| same_songs(found(), &t(artist)).iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids("宇多田ヒカル"), [2, 1]);
        assert_eq!(ids("Hikaru Utada"), [2]);
    }

    #[test]
    fn netease_words_join_lrclib_lines() {
        let base = |lrc: &str| Record { synced_lyrics: Some(lrc.into()), ..Default::default() };
        let net = |s| Record { yrc: Some("[1000,2000](1000,1500,0)Losing (2500,500,0)sleep".into()), duration: Some(s), ..Default::default() };
        let had = |lrc: &str, loose| Some(Cached { base: base(lrc), donor: None, loose, asked: false });
        let first = |c: Cached| c.song().map(|s| (s.word_sync, s.words[0].start, s.words[1].start)).unwrap();
        // The same words: LRCLIB's line start, NetEase's rhythm.
        assert_eq!(first(with_words(had("[00:20.00]Losing sleep", false), net(200.0), 200.0)), (true, 20.0, 21.5));
        // Other words: NetEase alone, but only for a recording of the same length.
        assert_eq!(first(with_words(had("[00:20.00]Something else here", false), net(200.0), 200.0)), (true, 1.0, 2.5));
        assert!(!first(with_words(had("[00:20.00]Something else here", false), net(205.0), 200.0)).0);
        assert_eq!(first(with_words(had("[00:20.00]Losing sleep", true), net(200.0), 200.0)), (true, 1.0, 2.5));
        assert_eq!(first(with_words(None, net(200.0), 200.0)), (true, 1.0, 2.5));
    }

    /// Needs the network: `cargo test netease_answers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn netease_answers() {
        let agent = agent();
        for (title, artist, duration) in [
            ("Blinding Lights", "The Weeknd", 200.0),
            ("Counting Stars", "OneRepublic", 257.0),
            ("First Love", "宇多田ヒカル", 258.0),
            ("bad guy", "Billie Eilish", 194.0),
        ] {
            let t = Track { title: title.into(), artist: artist.into(), duration, ..Default::default() };
            let s = parse(&netease(&agent, &t).unwrap().unwrap()).unwrap();
            println!("{title}: {} lines, first {:?} at {}", s.lines.len(), texts(&s.lines[0]), s.lines[0].start);
            assert!(s.word_sync && s.lines.len() > 15);
        }
        let none = Track { title: "zzqx no such song".into(), artist: "nobody at all".into(), duration: 100.0, ..Default::default() };
        assert!(netease(&agent, &none).unwrap().is_none());
    }

    fn texts(l: &Line) -> Vec<&str> {
        l.words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn languages_without_spaces_become_words() {
        let s = Song::from_lrc("[00:01.00]月亮代表我的心\n[00:06.00]君の名は、夢の中で\n[00:12.00]ฉันรักเธอมาก\n[00:18.00]ខ្ញុំស្រលាញ់អ្នក\n[00:24.00]사랑해 너를").unwrap();
        for l in &s.lines[..4] {
            println!("{:?}", texts(l));
            assert!(l.words.len() > 1 && !l.rtl);
            assert!(l.words[1..].iter().all(|w| w.glued) && !l.words[0].glued);
            assert!(l.words.windows(2).all(|w| w[0].start < w[1].start));
        }
        assert!(s.lines[4].words.iter().all(|w| !w.glued));
        assert_eq!(s.lines[0].words.iter().map(|w| w.text.as_str()).collect::<String>(), "月亮代表我的心");
        assert!(s.phrases.iter().all(|p| p.words.iter().map(|w| width(&w.text)).sum::<usize>() <= 18));
    }

    #[test]
    fn timings_survive_without_spaces() {
        let y = "lines:\n- text: 夜空星\n  start_ms: 1000\n  end_ms: 4000\n  words:\n  - text: 夜\n    start_ms: 1000\n  - text: 空\n    start_ms: 2000\n  - text: 星\n    start_ms: 3000\n";
        let s = Song::from_lyricsfile(y).unwrap();
        assert_eq!(s.words.iter().map(|w| w.start).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
        assert!(s.words[2].glued && !s.words[0].glued);
    }

    #[test]
    fn right_to_left_lines_are_ordered() {
        let s = Song::from_lrc("[00:01.00]أنا أحبك يا baby come هنا\n[00:05.00]I say שלום לך my friend\n[00:09.00]מה שלומך?").unwrap();
        assert!(s.lines[0].rtl && !s.lines[1].rtl && s.lines[2].rtl);
        assert_eq!(visual_order(&s.lines[0].words, true), [5, 3, 4, 2, 1, 0]);
        assert_eq!(visual_order(&s.lines[1].words, false), [0, 1, 3, 2, 4, 5]);
        assert_eq!(s.lines[2].words[1].text, "\u{200F}שלומך?\u{200F}");
        assert!(s.phrases.iter().take_while(|p| p.start < 5.0).all(|p| p.rtl));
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

    #[test]
    fn damaged_lyrics_never_break_anything() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % below.max(1)
        };
        let good = [
            "[00:01.00]Hello there, my (old) friend\n[00:04.50]♪\n[00:06.00][01:06.00]夜に駆ける 苦（にが）い?\n[00:09.00]مرحبا hello world!\n[ti:x]\n[00:12.00]",
            "{\"t\":0}\n[1000,3000](1000,500,0)Hel(1500,500,0)lo (2000,900,0)world\n[5000,2000](5000,900,0)苦(5900,100,0)（にが）(6000,900,0)い\n[8000,10](8000,5,0)作词 : x",
            "version: '1.0'\nlines:\n- text: Hello there\n  start_ms: 1000\n  end_ms: 3000\n  words:\n  - text: 'Hel'\n    start_ms: 1000\n  - text: 'lo '\n    start_ms: 1500\n  - text: there\n    start_ms: 2000\n    end_ms: 2900\n- text: สวัสดีชาวโลก\n  start_ms: 4000\n",
            "Artist - Song (Official Video) [4K] feat. İ — Album (from \"X\") - Remastered 2011",
        ];
        let bits = ["[", "]", "(", ")", ",", ":", "-", " ", "\n", "0", "9", "99999999999", "nan", "inf", "-1", "1e38", "♪", "İ", "（", "）", "苦", "\u{200F}", "م", "?", "!", "\u{0}", "🌙", "[00:00.00]", "(0,0,0)", "text: ", "  "];
        let mut found = std::collections::BTreeMap::<String, (usize, String)>::new();
        for _ in 0..40_000 {
            let mut t: Vec<char> = good[random(good.len())].chars().collect();
            for _ in 0..1 + random(6) {
                let (at, n) = (random(t.len()), random(8));
                let to = (at + n).min(t.len());
                match random(3) {
                    0 => drop(t.drain(at..to)),
                    1 => drop(t.splice(at..at, bits[random(bits.len())].chars())),
                    _ => drop(t.splice(at..to, bits[random(bits.len())].chars())),
                }
            }
            let t: String = t.into_iter().collect();
            let run = std::panic::catch_unwind(|| {
                let mut wrong = vec![];
                normalize(&Track { title: t.clone(), artist: t.clone(), ..Track::default() });
                clean_title(&t);
                let songs: Vec<Song> = [Song::from_lrc(&t), Song::from_yrc(&t), Song::from_lyricsfile(&t)].into_iter().flatten().collect();
                let donor = Song::from_lyricsfile(good[2]).unwrap();
                for s in songs {
                    for s in [s.clone().borrow_words(&donor), donor.clone().borrow_words(&s), s] {
                        for l in s.lines.iter().chain(&s.phrases) {
                            let mut order = visual_order(&l.words, l.rtl);
                            order.sort();
                            if order != (0..l.words.len()).collect::<Vec<_>>() { wrong.push("words lost in the order"); }
                            if l.words.is_empty() { wrong.push("an empty line"); }
                            if l.words.iter().any(|w| !w.start.is_finite() || !w.end.is_finite()) { wrong.push("a time that is no number"); }
                            if l.words.iter().any(|w| w.end < w.start) { wrong.push("a word ends before it starts"); }
                        }
                        if s.phrases.iter().map(|p| p.words.len()).sum::<usize>() != s.words.len() { wrong.push("words lost in phrases"); }
                    }
                }
                wrong
            });
            for w in run.unwrap_or(vec!["crash"]) {
                found.entry(w.into()).or_insert((0, t.clone())).0 += 1;
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }
}
