//! Asks Spotify for lists directly, as its web player does, so they come without opening its page.
//! Songs still play in that page. Off unless chosen in the settings.
//!
//! Translated to Rust from Meld (https://github.com/advik1710/Meld, commit aac5fec0, GPL-3.0):
//! SpotifyTotp.kt, SpotifyWebClient.kt, SpotifyHashRegistry.kt, SpotifyApi.kt and SpotifyParsers.kt.
//! Changed for NightRust in December 2026: only reading is kept, and answers have the form of spotify.js.
//!
//! The sign-in is kept by session.rs. Nothing here may write down or show a cookie, a token or the one-time code.
use crate::lyrics;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---- the one-time code (SpotifyTotp.kt) ----

const SECRET: &str = ",7/*F(\"rLJ2oxaKL^f+E1xvP@N";
const SECRET_VERSION: u32 = 61;
const PERIOD: u64 = 30;
const BLOCK: usize = 64;

fn code(seconds: u64) -> String {
    let key: String = SECRET.bytes().enumerate().map(|(i, c)| (c as usize ^ (i % 33 + 9)).to_string()).collect();
    hotp(key.as_bytes(), seconds / PERIOD, 6)
}

/// RFC 4226 over HMAC-SHA1.
fn hotp(key: &[u8], counter: u64, digits: usize) -> String {
    let digest = hmac_sha1(key, &counter.to_be_bytes());
    let at = (digest[19] & 0x0F) as usize;
    let binary = u32::from_be_bytes([digest[at] & 0x7F, digest[at + 1], digest[at + 2], digest[at + 3]]);
    format!("{:0digits$}", binary % 10u32.pow(digits as u32))
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK { block[..20].copy_from_slice(&sha1(key)) } else { block[..key.len()].copy_from_slice(key) }
    let inner = [&block.map(|b| b ^ 0x36)[..], message].concat();
    sha1(&[&block.map(|b| b ^ 0x5C)[..], &sha1(&inner)[..]].concat())
}

// It only has to match Spotify's protocol; it protects nothing of ours.
fn sha1(message: &[u8]) -> [u8; 20] {
    let mut padded = message.to_vec();
    padded.push(0x80);
    padded.resize(((message.len() + 8) / BLOCK + 1) * BLOCK - 8, 0);
    padded.extend((message.len() as u64 * 8).to_be_bytes());
    let mut state = [0x67452301u32, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut words = [0u32; 80];
    for chunk in padded.chunks_exact(BLOCK) {
        for (w, b) in words.iter_mut().zip(chunk.chunks_exact(4)) {
            *w = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..80 {
            words[i] = (words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (i, w) in words.iter().enumerate() {
            let mixed = match i / 20 {
                0 => ((b & c) | (!b & d)).wrapping_add(0x5A827999),
                1 => (b ^ c ^ d).wrapping_add(0x6ED9EBA1),
                2 => ((b & c) | (b & d) | (c & d)).wrapping_add(0x8F1BBCDC),
                _ => (b ^ c ^ d).wrapping_add(0xCA62C1D6),
            };
            let next = a.rotate_left(5).wrapping_add(mixed).wrapping_add(e).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0; 20];
    for (o, s) in out.chunks_exact_mut(4).zip(state) {
        o.copy_from_slice(&s.to_be_bytes());
    }
    out
}

// ---- the queries Spotify knows (SpotifyHashRegistry.kt) ----

const HASHES_URL: &str = "https://francescograzioso.github.io/Meld/spotify-gql-hashes-v2.json";
/// When the hashes below were put together; an older published list is not used.
const HASHES_UPDATED: &str = "2026-12-05T13:09:56Z";
const HASHES_AGAIN: Duration = Duration::from_secs(600);
/// Each query with its current hash and the one before it.
const HASHES: [(&str, &str, &str); 7] = [
    ("libraryV3", "83c39c86ce0bd2f045ba068154ef1bf7a75483951fa1c7f1bf28a77b9540f38c", "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455"),
    ("fetchPlaylist", "9d10e82a075b6d371a5a8161fc8b1b802ca55971d52bb79d127a0251a432c57e", "21ea11a6ac75a5f3e01fd365d29c18e0a4a8b7dc09f89bbb5d73910190c6acaf"),
    ("fetchLibraryTracks", "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240", ""),
    ("searchDesktop", "dd4baf2c2759133c5422531bda654eadd8363589991778e0496abb8b9d9a40bc", "eef7cc54888d91bdd6802623477873caa3948ae173a0c34fd86827b267e94c03"),
    ("queryArtistOverview", "eafb1620d783ece118e72fbfede2b0064483e029d3c1aafafa1c2de0e25a89e7", "9f8134ef565e78621f1e1793555bd6633c5ac144ae0f89604ed3ae3f80b3c8e6"),
    ("getAlbum", "0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f", "11c9cad9cb24c4f9e25ef9456f68621cfd6006a90f679e729c1d2f2fd70dfe16"),
    ("home", "e8cedfc1aa7cc8bad7a83a3f39456164fbca7eb92dd626640a5910991ec898c0", "5fb7da7a03ee2776c0670856609cb85a189a3cecc36cc160b91cde79063b9cf1"),
];

/// The current and earlier hashes of a published list, or None when it is unusable or too old.
fn published(text: &str) -> Option<HashMap<String, Vec<String>>> {
    let root: Value = serde_json::from_str(text).ok()?;
    let good = |v: &Value| v.as_str().filter(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).map(String::from);
    // Dates written this way sort as text.
    if root["schema_version"] != 1 || root["last_updated"].as_str()? < HASHES_UPDATED {
        return None;
    }
    let found: HashMap<_, _> = root["operations"]
        .as_object()?
        .iter()
        .filter(|(name, e)| HASHES.iter().any(|h| h.0 == *name) && e["status"] != "not_in_bundle")
        .filter_map(|(name, e)| Some((name.clone(), [Some(good(&e["hash"])?), good(&e["previous_hash"])].into_iter().flatten().collect())))
        .collect();
    (!found.is_empty()).then_some(found)
}

// ---- requests (SpotifyWebClient.kt and SpotifyApi.kt) ----

const QUERY_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
/// Gives the playlist Spotify makes for a song, as "Go to song radio" does in its player.
const RADIO_URL: &str = "https://spclient.wg.spotify.com/inspiredby-mix/v2/seed_to_playlist";
const TOKEN_URL: &str = "https://open.spotify.com/api/token";
const CLIENT_TOKEN_URL: &str = "https://clienttoken.spotify.com/v1/clienttoken";
const SITE: &str = "https://open.spotify.com";
const APP_VERSION: &str = "1.2.96.390.gd46a85db";
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:153.0) Gecko/20100101 Firefox/153.0";
const WEB_CLIENT_ID: &str = "d8a5ed958d274c2e8ee717e6a4b0971d";
const MOST_BYTES: u64 = 2 * 1024 * 1024;
const CLIENT_TOKEN_LASTS: Duration = Duration::from_secs(13 * 24 * 3600);
const MARGIN: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(5);
const LONGEST_REST: Duration = Duration::from_secs(60);

type Answer<T> = Result<T, String>;
struct Reply {
    status: u16,
    body: String,
    /// Seconds Spotify wants to be left alone.
    rest: Option<u64>,
}

struct Spotify {
    http: ureq::Agent,
    /// Sent to open.spotify.com only, for the token. Kept in memory only.
    cookies: Vec<(String, String)>,
    zone: String,
    access: Option<(String, Instant)>,
    client: Option<(String, Instant)>,
    /// After Spotify refused the sign-in or asked for a rest, nothing is sent until then.
    quiet: Option<(Instant, String)>,
    hashes: HashMap<String, Vec<String>>,
    accepted: HashMap<String, String>,
    hashes_asked: Option<Instant>,
}

impl Spotify {
    fn new(cookies: Vec<(String, String)>, zone: String) -> Spotify {
        let http = lyrics::agent().config().clone();
        let http = ureq::Agent::new_with_config(http_config(http));
        let (hashes, accepted) = Default::default();
        Spotify { http, cookies, zone, access: None, client: None, quiet: None, hashes, accepted, hashes_asked: None }
    }

    fn read(&mut self, sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>, keep_cookies: bool) -> Answer<Reply> {
        let mut r = sent.map_err(|_| "Can't reach Spotify".to_string())?;
        if keep_cookies {
            let set: Vec<String> = r.headers().get_all("set-cookie").iter().filter_map(|c| c.to_str().ok()).map(String::from).collect();
            for c in set {
                self.capture(&c);
            }
        }
        let rest = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
        let status = r.status().as_u16();
        let body = r.body_mut().with_config().limit(MOST_BYTES).read_to_string().map_err(|_| "Spotify's answer could not be read".to_string())?;
        Ok(Reply { status, body, rest })
    }

    fn capture(&mut self, header: &str) {
        let mut parts = header.split(';').map(str::trim);
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return };
        self.cookies.retain(|c| c.0 != name);
        if !value.is_empty() && !parts.any(|p| p.eq_ignore_ascii_case("max-age=0")) {
            self.cookies.push((name.into(), value.into()));
        }
    }

    fn fetch_access(&mut self) -> Answer<()> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let code = code(now.as_secs());
        let url = format!("{TOKEN_URL}?reason=init&productType=web-player&totp={code}&totpServer={code}&totpVer={SECRET_VERSION}");
        let cookies = self.cookies.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ");
        let sent = self.http.get(&url).header("accept", "*/*").header("referer", format!("{SITE}/")).header("cookie", cookies).call();
        let r = self.read(sent, true)?;
        if r.status >= 400 {
            return Err(format!("Spotify refused the sign-in (HTTP {})", r.status));
        }
        let v: Value = serde_json::from_str(&r.body).map_err(|_| "Spotify's sign-in answer could not be read")?;
        // The live test runs signed out.
        let signed_out_test = cfg!(test) && !self.cookies.iter().any(|c| c.0 == "sp_dc");
        if v["isAnonymous"] != false && !signed_out_test {
            return Err("Spotify no longer accepts this sign-in".into());
        }
        let token = v["accessToken"].as_str().ok_or("Spotify gave no access")?;
        let ends = Duration::from_millis(v["accessTokenExpirationTimestampMs"].as_u64().unwrap_or(0));
        // At least a minute, so a wrong clock does not ask again for every list.
        let lasts = ends.saturating_sub(now + MARGIN).max(MARGIN);
        self.access = Some((token.into(), Instant::now() + lasts));
        Ok(())
    }

    fn fetch_client(&mut self) -> Answer<()> {
        let device = self.cookies.iter().find(|c| c.0 == "sp_t").map_or_else(random_id, |c| c.1.clone());
        let body = json!({"client_data": {"client_version": APP_VERSION, "client_id": WEB_CLIENT_ID, "js_sdk_data": {
            "device_brand": "unknown", "device_model": "unknown", "os": "android", "os_version": "unknown",
            "device_id": device, "device_type": "computer"}}});
        // Not send_json: Spotify refuses the "; charset=utf-8" it adds.
        let sent = self
            .http
            .post(CLIENT_TOKEN_URL)
            .header("accept", "application/json")
            .header("origin", SITE)
            .header("referer", format!("{SITE}/"))
            .content_type("application/json")
            .send(body.to_string());
        let r = self.read(sent, false)?;
        let v: Value = serde_json::from_str(&r.body).unwrap_or_default();
        let token = v["granted_token"]["token"].as_str().filter(|_| r.status < 400).ok_or(format!("Spotify gave no client token (HTTP {})", r.status))?;
        self.client = Some((token.into(), Instant::now() + CLIENT_TOKEN_LASTS));
        Ok(())
    }

    fn tokens(&mut self) -> Answer<(String, String)> {
        let usable = |t: &Option<(String, Instant)>| t.as_ref().filter(|t| Instant::now() < t.1).map(|t| t.0.clone());
        if usable(&self.access).is_none() {
            self.fetch_access()?;
        }
        if usable(&self.client).is_none() {
            self.fetch_client()?;
        }
        usable(&self.access).zip(usable(&self.client)).ok_or("Spotify gave no access".into())
    }

    /// Sends one request: renews a refused token once, waits once when asked to, repeats a failed one once.
    fn execute(&mut self, url: &str, body: Option<&str>) -> Answer<Reply> {
        let (mut renewed, mut waited, mut retried) = (false, false, false);
        loop {
            if let Some((until, why)) = &self.quiet {
                if Instant::now() < *until {
                    return Err(why.clone());
                }
                self.quiet = None;
            }
            let (access, client) = match self.tokens() {
                Ok(t) => t,
                Err(why) => {
                    // Remembered briefly, so what is asked next fails at once.
                    self.quiet = Some((Instant::now() + Duration::from_secs(30), why.clone()));
                    return Err(why);
                }
            };
            let request = ureq::http::Request::builder()
                .uri(url)
                .header("accept", "application/json")
                .header("origin", SITE)
                .header("referer", format!("{SITE}/"))
                .header("app-platform", "WebPlayer")
                .header("authorization", format!("Bearer {access}"))
                .header("spotify-app-version", APP_VERSION)
                .header("client-token", client);
            let sent = match body {
                Some(b) => request.method("POST").header("content-type", "application/json").body(b).map_err(ureq::Error::from).and_then(|r| self.http.run(r)),
                None => request.method("GET").body(()).map_err(ureq::Error::from).and_then(|r| self.http.run(r)),
            };
            match self.read(sent, false) {
                Ok(r) if r.status == 401 => {
                    if renewed {
                        return Err("Spotify no longer accepts this sign-in".into());
                    }
                    renewed = true;
                    (self.access, self.client) = (None, None);
                }
                Ok(r) if r.status == 429 => {
                    let wait = Duration::from_secs(r.rest.unwrap_or(2));
                    if waited || wait > LONGEST_WAIT {
                        let why = "Spotify asks to wait a little".to_string();
                        self.quiet = Some((Instant::now() + wait.min(LONGEST_REST), why.clone()));
                        return Err(why);
                    }
                    waited = true;
                    std::thread::sleep(wait);
                }
                Ok(r) if r.status < 500 => return Ok(r),
                other => {
                    if retried {
                        return Err(other.err().unwrap_or("Spotify has a problem".into()));
                    }
                    retried = true;
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    }

    fn candidates(&self, operation: &str) -> Vec<String> {
        let known = HASHES.iter().filter(|h| h.0 == operation).flat_map(|h| [h.1, h.2]).filter(|h| !h.is_empty()).map(String::from);
        self.accepted.get(operation).cloned().into_iter().chain(self.hashes.get(operation).cloned().unwrap_or_default()).chain(known).collect()
    }

    /// Spotify changes the hashes now and then; Meld's authors publish the new ones.
    fn refresh_hashes(&mut self) {
        if self.hashes_asked.is_some_and(|t| t.elapsed() < HASHES_AGAIN) {
            return;
        }
        self.hashes_asked = Some(Instant::now());
        let sent = self.http.get(HASHES_URL).call();
        if let Some(new) = self.read(sent, false).ok().filter(|r| r.status == 200).and_then(|r| published(&r.body)) {
            self.hashes = new;
            self.accepted.clear();
        }
    }

    fn query(&mut self, operation: &str, variables: Value) -> Answer<Value> {
        let (mut tried, mut refreshed) = (Vec::new(), false);
        loop {
            let Some(hash) = self.candidates(operation).into_iter().find(|h| !tried.contains(h)) else {
                if refreshed {
                    return Err("Spotify has changed how lists are asked for".into());
                }
                refreshed = true;
                self.refresh_hashes();
                continue;
            };
            let body = json!({"variables": variables, "operationName": operation,
                "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}}});
            let r = self.execute(QUERY_URL, Some(&body.to_string()))?;
            if let Some(data) = read_answer(&r)? {
                self.accepted.insert(operation.into(), hash);
                return Ok(data);
            }
            tried.push(hash);
        }
    }

    // ---- what NightRust asks for, answered in the form of spotify.js ----

    fn answer(&mut self, what: &str, arg: &str) -> Answer<Value> {
        match what {
            "home" => self.home(),
            "library" => self.library(),
            "search" => self.search(arg),
            "list" => match arg.trim_matches('/').split_once('/') {
                Some(("playlist", id)) => self.playlist(id),
                Some(("album", id)) => self.album(id),
                Some(("artist", id)) => self.artist(id),
                Some(("collection", "tracks")) => self.liked(),
                _ => Err("Unknown list".into()),
            },
            "radio" => self.radio(arg),
            _ => Err("Unknown request".into()),
        }
    }

    /// The mix Spotify makes for a song.
    fn radio(&mut self, id: &str) -> Answer<Value> {
        let r = self.execute(&format!("{RADIO_URL}/spotify:track:{id}?response-format=json"), None)?;
        let mix = mix(&r.body).ok_or("Spotify has no mix for this song")?;
        let page = self.playlist(&mix)?;
        if items(&page["shelves"][0]).is_empty() { Err("Spotify's mix came back empty".into()) } else { Ok(page) }
    }

    fn home(&mut self) -> Answer<Value> {
        let zone = if self.zone.is_empty() { "UTC" } else { &self.zone };
        let v = json!({"homeEndUserIntegration": "INTEGRATION_WEB_PLAYER", "timeZone": zone, "sp_t": "", "facet": "",
            "sectionItemsLimit": 10, "includeEpisodeContentRatingsV2": false});
        let shelves = home(&self.query("home", v)?);
        if shelves.is_empty() { Err("Spotify's home came back empty".into()) } else { Ok(json!({"shelves": shelves})) }
    }

    fn library(&mut self) -> Answer<Value> {
        let mut items = vec![json!({"list": "/collection/tracks", "title": "Liked Songs", "artist": "Playlist", "art": ""})];
        for filter in ["Playlists", "Albums", "Artists"] {
            items.extend(self.pages(50, |s, offset| {
                let v = json!({"filters": [filter], "order": null, "textFilter": "",
                    "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"], "limit": 50, "offset": offset,
                    "flatten": true, "expandedFolders": [], "folderUri": null, "includeFoldersWhenFlattening": false});
                let data = s.query("libraryV3", v)?;
                let list = data["me"]["libraryV3"].clone();
                if list.is_object() { Ok(list) } else { Err(CHANGED.into()) }
            }, |e| card(&e["item"]["data"], uri(&e["item"])))?);
        }
        Ok(json!({"shelves": [{"title": "Your library", "items": items}]}))
    }

    fn liked(&mut self) -> Answer<Value> {
        let songs = self.pages(50, |s, offset| {
            let data = s.query("fetchLibraryTracks", json!({"offset": offset, "limit": 50}))?;
            let list = data["me"]["library"]["tracks"].clone();
            if list.is_object() { Ok(list) } else { Err(CHANGED.into()) }
        }, |e| song(&e["track"]["data"], uri(&e["track"]), None))?;
        Ok(json!({"title": "Liked Songs", "artist": "", "art": "", "shelves": [{"title": "", "items": songs}]}))
    }

    fn playlist(&mut self, id: &str) -> Answer<Value> {
        let mut head = Value::Null;
        let songs = self.pages(100, |s, offset| {
            let v = json!({"uri": format!("spotify:playlist:{id}"), "offset": offset, "limit": 100, "enableWatchFeedEntrypoint": false});
            let mut root = s.query("fetchPlaylist", v)?["playlistV2"].take();
            let list = root["content"].take();
            if !list.is_object() {
                return Err(CHANGED.into());
            }
            head = root;
            Ok(list)
        }, |e| song(&e["itemV2"]["data"], uri(&e["itemV2"]), None))?;
        Ok(json!({"title": text(&head["name"]), "artist": "", "art": art(&head["images"]["items"][0]), "shelves": [{"title": "", "items": songs}]}))
    }

    fn album(&mut self, id: &str) -> Answer<Value> {
        let mut head = Value::Null;
        let mut songs = self.pages(50, |s, offset| {
            let v = json!({"uri": format!("spotify:album:{id}"), "locale": "", "offset": offset, "limit": 50});
            let mut root = s.query("getAlbum", v)?["albumUnion"].take();
            let list = root["tracksV2"].take();
            if !list.is_object() {
                return Err(CHANGED.into());
            }
            head = root;
            Ok(list)
        }, |e| song(&e["track"], None, None))?;
        let (title, art) = (text(&head["name"]), art(&head["coverArt"]));
        for s in &mut songs {
            (s["album"], s["art"]) = (json!(title), json!(art));
        }
        Ok(json!({"title": title, "artist": artists(&head), "art": art, "shelves": [{"title": "", "items": songs}]}))
    }

    fn artist(&mut self, id: &str) -> Answer<Value> {
        let data = self.query("queryArtistOverview", json!({"uri": format!("spotify:artist:{id}"), "locale": ""}))?;
        artist(&data["artistUnion"]).ok_or(CHANGED.into())
    }

    fn search(&mut self, words: &str) -> Answer<Value> {
        let v = json!({"searchTerm": words, "offset": 0, "limit": 20, "numberOfTopResults": 5, "includeAudiobooks": false,
            "includeArtistHasConcertsField": false, "includePreReleases": false, "includeLocalConcertsField": false,
            "includeAuthors": false, "includeAlbumPreReleases": false, "includeEpisodeContentRatingsV2": false,
            "isPrefix": null, "sectionFilters": ["GENERIC"]});
        found(&self.query("searchDesktop", v)?["searchV2"]).ok_or(CHANGED.into())
    }

    /// Reads a long list part by part. Stops at `MOST` songs, as the page does.
    fn pages(
        &mut self, limit: usize, mut ask: impl FnMut(&mut Spotify, usize) -> Answer<Value>, read: impl Fn(&Value) -> Option<Value>,
    ) -> Answer<Vec<Value>> {
        let (mut out, mut offset) = (Vec::<Value>::new(), 0);
        while offset < MOST {
            let list = ask(self, offset)?;
            let raw = items(&list);
            let had = out.len();
            for item in raw.iter().filter_map(&read) {
                // Spotify ignoring the offset would repeat the first part.
                if !out.iter().any(|o| o["id"] == item["id"] && o["list"] == item["list"]) {
                    out.push(item);
                }
            }
            offset += raw.len();
            let more = list["totalCount"].as_u64().map_or(raw.len() >= limit, |t| (offset as u64) < t);
            if raw.is_empty() || !more || out.len() == had && offset > raw.len() {
                break;
            }
        }
        Ok(out)
    }
}

/// The id of the playlist in Spotify's answer about a song's mix.
fn mix(body: &str) -> Option<String> {
    let root: Value = serde_json::from_str(body).ok()?;
    let id = root["mediaItems"][0]["uri"].as_str()?.strip_prefix("spotify:playlist:")?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.into())
}

const MOST: usize = 200;
const CHANGED: &str = "Spotify's answer has changed";

fn http_config(from: ureq::config::Config) -> ureq::config::Config {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .tls_config(from.tls_config().clone())
        .build()
}

/// A random version 4 UUID.
fn random_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let part = || RandomState::new().hash_one(Instant::now());
    let (a, b) = (part(), part());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 48 & 0x3fff | 0x8000, b & 0xffff_ffff_ffff)
}

/// The data of an answer, or None when Spotify does not know the hash.
fn read_answer(r: &Reply) -> Answer<Option<Value>> {
    if r.status == 412 {
        return Ok(None);
    }
    let mut root: Value = serde_json::from_str(&r.body).unwrap_or_default();
    let errors: Vec<&str> = items_of(&root["errors"]).iter().filter_map(|e| e["message"].as_str()).collect();
    if errors.iter().any(|e| e.to_lowercase().contains("persistedquerynotfound")) {
        return Ok(None);
    }
    if !(200..300).contains(&r.status) {
        return Err(format!("Spotify refused the list (HTTP {})", r.status));
    }
    match root["data"].take() {
        Value::Object(d) if d.values().any(|v| !v.is_null()) => Ok(Some(Value::Object(d))),
        _ => Err(CHANGED.into()),
    }
}

// ---- reading answers (SpotifyParsers.kt) ----

fn items_of(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}
fn items(v: &Value) -> &[Value] {
    items_of(&v["items"])
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn uri(v: &Value) -> Option<&str> {
    v["_uri"].as_str().or(v["uri"].as_str())
}
/// The smallest picture that is still sharp, or else the first.
fn art(v: &Value) -> &str {
    let all = items_of(&v["sources"]);
    let sharp = all.iter().filter(|s| s["width"].as_u64().is_some_and(|w| w >= 300)).min_by_key(|s| s["width"].as_u64());
    sharp.or(all.first()).map_or("", |s| text(&s["url"]))
}
fn artists(v: &Value) -> String {
    items(&v["artists"]).iter().filter_map(|a| a["profile"]["name"].as_str()).collect::<Vec<_>>().join(", ")
}

/// None for anything but a named song, so episodes and local files never pose as songs.
fn song(v: &Value, from: Option<&str>, album: Option<&Value>) -> Option<Value> {
    let id = from.or(uri(v))?.strip_prefix("spotify:track:").filter(|id| !id.is_empty())?;
    if v["__typename"].as_str().is_some_and(|t| t != "Track") || v["playability"]["playable"] == false {
        return None;
    }
    let title = v["name"].as_str().filter(|n| !n.trim().is_empty())?;
    let album = album.unwrap_or(&v["albumOfTrack"]);
    let long = v["duration"]["totalMilliseconds"].as_f64().or(v["trackDuration"]["totalMilliseconds"].as_f64()).or(v["durationMs"].as_f64());
    let by = items(&v["artists"]).first().and_then(|a| a["uri"].as_str()?.strip_prefix("spotify:artist:")).map_or(String::new(), |a| format!("/artist/{a}"));
    Some(json!({"id": id, "title": title, "artist": artists(v), "by": by, "album": text(&album["name"]),
        "duration": long.unwrap_or(0.0).clamp(0.0, 1e9) / 1000.0, "art": art(&album["coverArt"])}))
}

/// A playlist, album or artist.
fn card(v: &Value, from: Option<&str>) -> Option<Value> {
    let (kind, id) = from.or(uri(v))?.strip_prefix("spotify:")?.split_once(':').filter(|(_, id)| !id.is_empty())?;
    let (title, artist, art) = match kind {
        "playlist" => (text(&v["name"]), text(&v["ownerV2"]["data"]["name"]).to_string(), art(&v["images"]["items"][0])),
        "album" => (text(&v["name"]), artists(v), art(&v["coverArt"])),
        "artist" => (v["profile"]["name"].as_str().unwrap_or(text(&v["name"])), "Artist".to_string(), art(&v["visuals"]["avatarImage"])),
        _ => return None,
    };
    (!title.is_empty()).then(|| json!({"list": format!("/{kind}/{id}"), "title": title, "artist": artist, "art": art}))
}

fn shelf(title: &str, items: Vec<Value>) -> Option<Value> {
    (!items.is_empty()).then(|| json!({"title": title, "items": items}))
}

fn home(data: &Value) -> Vec<Value> {
    let sections = items(&data["home"]["sectionContainer"]["sections"]).iter();
    sections
        .filter_map(|s| {
            let t = &s["data"]["title"];
            let title = ["transformedLabel", "translatedBaseText", "text"].iter().find_map(|k| t[*k].as_str()).unwrap_or("");
            shelf(title, items(&s["sectionItems"]).iter().filter_map(|i| card(&i["content"]["data"], None)).collect())
        })
        .collect()
}

fn artist(root: &Value) -> Option<Value> {
    let name = root["profile"]["name"].as_str()?;
    let d = &root["discography"];
    let songs = items(&d["topTracks"]).iter().filter_map(|e| song(&e["track"], None, None)).collect();
    let mut albums: Vec<Value> = Vec::new();
    for a in items(&d["albums"]).iter().flat_map(|g| items(&g["releases"])).filter_map(|a| card(a, None)) {
        if !albums.contains(&a) {
            albums.push(a);
        }
    }
    let related = items(&root["relatedContent"]["relatedArtists"]).iter().filter_map(|a| card(a, None)).collect();
    let shelves: Vec<Value> = [shelf("", songs), shelf("Albums", albums), shelf("Similar artists", related)].into_iter().flatten().collect();
    Some(json!({"title": name, "artist": "", "art": art(&root["visuals"]["avatarImage"]), "shelves": shelves}))
}

fn found(root: &Value) -> Option<Value> {
    root.as_object()?;
    let songs = items(&root["tracksV2"]).iter().filter_map(|e| song(&e["item"]["data"], uri(&e["item"]), None)).collect();
    let cards = |list: &str, most: usize| items(&root[list]).iter().filter_map(|e| card(&e["data"], None)).take(most).collect::<Vec<_>>();
    let both = [cards("artists", 6), cards("albumsV2", 14)].concat();
    let shelves: Vec<Value> = [shelf("Songs", songs), shelf("Libraries", cards("playlists", 20)), shelf("Artists and albums", both)].into_iter().flatten().collect();
    Some(json!({"shelves": shelves}))
}

// ---- on a thread of its own ----

/// Requests that can be answered here. The others need Spotify's page.
pub fn answers(request: &Value) -> bool {
    request["page"].is_null() && matches!(request["what"].as_str(), Some("home" | "library" | "search" | "list" | "radio"))
}

pub struct Direct {
    /// The sign-in this was started with, to notice another one.
    pub cookie: String,
    ask: Sender<Value>,
    done: Receiver<Result<String, Value>>,
}

impl Direct {
    /// `cookie` is the `sp_dc` of the user's own sign-in in NightRust.
    pub fn new(cookie: String, zone: String) -> Direct {
        let (ask, asked) = channel::<Value>();
        let (tell, done) = channel();
        let cookies = vec![("sp_dc".to_string(), cookie.clone())];
        std::thread::spawn(move || {
            let mut spotify = Spotify::new(cookies, zone);
            for request in asked {
                let answer = match spotify.answer(text(&request["what"]), text(&request["arg"])) {
                    Ok(page) => Ok(json!({"type": "page", "n": request["n"], "page": page}).to_string()),
                    Err(_) => Err(request),
                };
                if tell.send(answer).is_err() {
                    break;
                }
            }
        });
        Direct { cookie, ask, done }
    }
    pub fn ask(&self, request: Value) {
        let _ = self.ask.send(request);
    }
    /// What has been answered since: a message like the page's, or the request that failed.
    pub fn done(&self) -> Vec<Result<String, Value>> {
        self.done.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn the_one_time_code_follows_the_standards() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        assert_eq!(hex(&hmac_sha1(&[0x0b; 20], b"Hi There")), "b617318655057264e28bc0b6fb378c8ef146be00");
        assert_eq!(hex(&hmac_sha1(&[0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First")), "aa4ae5e15272d00e95705637ce8a3b55ed402112");
        let key = b"12345678901234567890";
        assert_eq!((0..3).map(|n| hotp(key, n, 6)).collect::<Vec<_>>(), ["755224", "287082", "359152"]);
        assert_eq!(hotp(key, 1_111_111_109 / 30, 8), "07081804");
        assert_eq!(code(0).len(), 6);
    }

    fn track(id: &str) -> Value {
        json!({"__typename": "Track", "uri": format!("spotify:track:{id}"), "name": "Dreamer", "duration": {"totalMilliseconds": 210500},
            "artists": {"items": [{"uri": "spotify:artist:L", "profile": {"name": "Laufey"}}, {"uri": "spotify:artist:M", "profile": {"name": "Moe"}}]},
            "albumOfTrack": {"name": "Bewitched", "uri": "spotify:album:B", "coverArt": {"sources": [
                {"url": "s", "width": 64}, {"url": "l", "width": 640}, {"url": "m", "width": 300}]}}})
    }

    #[test]
    fn answers_have_the_form_the_player_reads() {
        let album = json!({"uri": "spotify:album:B", "name": "Bewitched", "artists": {"items": [{"profile": {"name": "Laufey"}}]}});
        let data = json!({"tracksV2": {"items": [
                {"item": {"__typename": "TrackResponseWrapper", "data": track("a")}},
                {"item": {"data": {"__typename": "Episode", "uri": "spotify:episode:x", "name": "Talk"}}}]},
            "albumsV2": {"items": [{"data": album}]},
            "artists": {"items": [{"data": {"uri": "spotify:artist:L", "profile": {"name": "Laufey"}}}]}, "playlists": {"items": []}});
        let page = found(&data).unwrap();
        assert_eq!(page["shelves"].as_array().unwrap().len(), 2);
        let mut p = crate::music::Player::of(crate::config::Service::Spotify, 1.0);
        p.open(crate::music::Kind::Search("laufey".into()));
        let r = p.take_direct(answers).pop().unwrap();
        p.answered(Ok(json!({"type": "page", "n": r["n"], "page": page}).to_string()));
        let shelves = &p.page().shelves;
        let s = &shelves[0].items[0];
        assert_eq!((&*s.id, &*s.artist, &*s.by, &*s.album, s.duration, &*s.art), ("a", "Laufey, Moe", "/artist/L", "Bewitched", 210.5, "m"));
        assert_eq!(shelves[0].items.len(), 1);
        assert_eq!((&*shelves[1].items[0].list, &*shelves[1].items[1].list), ("/artist/L", "/album/B"));

        let data = json!({"home": {"sectionContainer": {"sections": {"items": [
            {"data": {"title": {"transformedLabel": "Made for you"}}, "sectionItems": {"items": [
                {"content": {"data": {"uri": "spotify:playlist:P", "name": "Mix", "ownerV2": {"data": {"name": "Spotify"}}}}}, {"content": {}}]}},
            {"data": {"title": {}}, "sectionItems": {"items": []}}]}}}});
        assert_eq!(home(&data), [json!({"title": "Made for you", "items": [{"list": "/playlist/P", "title": "Mix", "artist": "Spotify", "art": ""}]})]);
        assert!(artist(&json!({"profile": {"name": "Laufey"}, "discography": {"topTracks": {"items": [{"track": track("a")}]}}})).unwrap()["shelves"][0]["items"][0]["id"] == "a");
        assert!(artist(&Value::Null).is_none() && found(&Value::Null).is_none());
    }

    #[test]
    fn refusals_and_new_hashes() {
        let r = |status, body: &str| read_answer(&Reply { status, body: body.into(), rest: None });
        assert_eq!(r(412, ""), Ok(None));
        assert_eq!(r(200, r#"{"errors":[{"message":"PersistedQueryNotFound"}]}"#), Ok(None));
        assert!(r(403, "{}").is_err() && r(200, "<html>").is_err() && r(200, r#"{"data":{"home":null}}"#).is_err());
        assert_eq!(r(200, r#"{"data":{"a":1}}"#), Ok(Some(json!({"a": 1}))));
        let list = |date: &str, hash: &str| json!({"schema_version": 1, "last_updated": date, "operations": {"home": {"hash": hash}, "other": {"hash": hash}}}).to_string();
        let new = published(&list("2026-12-27T00:00:00Z", &"a".repeat(64))).unwrap();
        assert!(new.len() == 1 && new["home"] == ["a".repeat(64)]);
        assert!(published(&list("2026-12-01T00:00:00Z", &"a".repeat(64))).is_none());
        assert!(published(&list("2026-12-27T00:00:00Z", "bad")).is_none());
    }

    #[test]
    fn long_lists_are_read_in_parts() {
        let mut s = Spotify::new(Vec::new(), String::new());
        let part = |from: usize, n: usize, total: usize| json!({"totalCount": total, "items": (from..from + n).map(|i| json!({"id": i})).collect::<Vec<_>>()});
        let all = s.pages(50, |_, at| Ok(part(at, 50.min(120 - at), 120)), |v| Some(v.clone())).unwrap();
        assert_eq!(all.len(), 120);
        // The same part again and again must end.
        assert_eq!(s.pages(50, |_, _| Ok(part(0, 50, 900)), |v| Some(v.clone())).unwrap().len(), 50);
        assert_eq!(s.pages(50, |_, at| Ok(part(at, 50, 900)), |v| Some(v.clone())).unwrap().len(), MOST);
    }

    #[test]
    fn cookies_are_renewed() {
        let mut s = Spotify::new(vec![("sp_dc".into(), "old".into())], String::new());
        s.capture("sp_dc=new; Path=/; Secure");
        assert_eq!(s.cookies, [("sp_dc".to_string(), "new".to_string())]);
        s.capture("sp_dc=; Max-Age=0");
        assert!(s.cookies.is_empty());
        assert_eq!(random_id().len(), 36);
    }

    /// Asks Spotify itself, signed out: `cargo test spotify_answers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn spotify_answers() {
        let mut s = Spotify::new(Vec::new(), "Europe/London".into());
        let count = |v: &Value| v["shelves"].as_array().into_iter().flatten().map(|s| items(s).len()).collect::<Vec<_>>();
        let mut bad = Vec::new();
        for (what, arg) in [
            ("home", ""),
            ("search", "laufey"),
            ("list", "/album/4aawyAB9vmqN3uQ7FjRGTy"),
            ("list", "/artist/0OdUWJ0sBjDrqHygGUXeCF"),
            ("list", "/playlist/37i9dQZF1DXcBWIGoYBM5M"),
            ("radio", "4cOdK2wGLETKBW3PvgPWqT"),
        ] {
            match s.answer(what, arg) {
                Ok(v) => {
                    println!("{what} {arg}: {} {:?}", v["title"], count(&v));
                    if count(&v).iter().sum::<usize>() == 0 {
                        bad.push(arg);
                    }
                }
                Err(why) => {
                    println!("{what} {arg}: FAILED {why}");
                    bad.push(what);
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn the_mix_of_a_song_is_a_playlist() {
        assert_eq!(mix(r#"{"total":1,"mediaItems":[{"uri":"spotify:playlist:37i9dQ"}]}"#).as_deref(), Some("37i9dQ"));
        for bad in ["", "{}", r#"{"mediaItems":[]}"#, r#"{"mediaItems":[{"uri":"spotify:album:a"}]}"#, r#"{"mediaItems":[{"uri":"spotify:playlist:"}]}"#] {
            assert_eq!(mix(bad), None);
        }
    }

    #[test]
    fn strange_answers_never_hang_a_page() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % below.max(1)
        };
        /// Every place in the answer, as a path.
        fn places(v: &Value, at: String, out: &mut Vec<String>) {
            match v {
                Value::Object(o) => o.iter().for_each(|(k, v)| places(v, format!("{at}/{k}"), out)),
                Value::Array(a) => a.iter().enumerate().for_each(|(k, v)| places(v, format!("{at}/{k}"), out)),
                _ => {}
            }
            out.push(at);
        }
        let album = json!({"uri": "spotify:album:B", "name": "B", "artists": {"items": [{"profile": {"name": "L"}}]}});
        let good = json!({"tracksV2": {"items": [{"item": {"data": track("a")}}]}, "albumsV2": {"items": [{"data": album}]},
            "artists": {"items": [{"data": {"uri": "spotify:artist:L", "profile": {"name": "L"}}}]}, "playlists": {"items": []},
            "profile": {"name": "L"}, "discography": {"topTracks": {"items": [{"track": track("a")}]}, "albums": {"items": [{"releases": {"items": [album]}}]}},
            "home": {"sectionContainer": {"sections": {"items": [{"data": {"title": {"text": "M"}}, "sectionItems": {"items": [{"content": {"data": album}}]}}]}}}});
        let odd = [Value::Null, json!(""), json!(-1), json!(1e300), json!([]), json!({}), json!("spotify:"), json!("spotify:track:"), json!([null]), json!(true)];
        let mut all = vec![];
        places(&good, String::new(), &mut all);
        let mut hung = vec![];
        for _ in 0..20_000 {
            let mut v = good.clone();
            for _ in 0..1 + random(3) {
                if let Some(x) = v.pointer_mut(&all[random(all.len())]) {
                    *x = odd[random(odd.len())].clone();
                }
            }
            for page in [found(&v), artist(&v), Some(json!({"shelves": home(&v)}))].into_iter().flatten() {
                let mut p = crate::music::Player::of(crate::config::Service::Spotify, 1.0);
                p.open(crate::music::Kind::Search("x".into()));
                let r = p.take_direct(answers).pop().unwrap();
                p.answered(Ok(json!({"type": "page", "n": r["n"], "page": page}).to_string()));
                if p.page().load != crate::music::Load::Done { hung.push(page.to_string()); }
                if p.page().shelves.iter().flat_map(|s| &s.items).any(|i| !i.duration.is_finite() || i.id.is_empty() && i.list.is_empty()) { hung.push(format!("bad item: {page}")); }
            }
        }
        assert!(hung.is_empty(), "{} of them, such as {}", hung.len(), hung[0]);
    }
}
