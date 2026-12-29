//! Small covers for lists, fetched in the background.
use crate::lyrics;
use crate::media::{self, Cover};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// Pictures in lists, and the one for the full-screen player until a better cover is found.
pub const SMALL: u32 = 226;
pub const LARGE: u32 = 544;
/// Bytes of pictures kept. What is on the screen always stays.
const KEPT: usize = 14 << 20;
/// Numbers of these pictures start here, clear of the player's covers.
pub const FIRST: i32 = 1_000_000;

struct Kept {
    id: i32,
    cover: Cover,
    used: u64,
}

pub struct Thumbs {
    kept: HashMap<String, Kept>,
    asked: HashSet<String>,
    jobs: Sender<(String, u32)>,
    done: Receiver<(String, Option<Cover>)>,
    next: i32,
    now: u64,
}

impl Thumbs {
    pub fn new() -> Thumbs {
        let (jobs, rx) = channel::<(String, u32)>();
        let (send, done) = channel();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..3 {
            let (rx, send) = (rx.clone(), send.clone());
            std::thread::spawn(move || {
                let agent = lyrics::agent();
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok((url, size)) = job else { return };
                    let bytes = agent.get(&url).call().and_then(|mut r| r.body_mut().read_to_vec()).ok();
                    let cover = bytes.and_then(|b| media::decode_to(&b, size * 2).ok()).map(square).map(|c| c.at_most(size));
                    if send.send((url, cover)).is_err() {
                        return;
                    }
                }
            });
        }
        Thumbs { kept: HashMap::new(), asked: HashSet::new(), jobs, done, next: FIRST, now: 0 }
    }

    /// Takes in what has arrived; call once per frame.
    pub fn arrive(&mut self) {
        self.now += 1;
        while let Ok((url, cover)) = self.done.try_recv() {
            // One that failed stays in `asked`, so it is not tried over and over.
            if let Some(cover) = cover {
                self.asked.remove(&url);
                self.next += 1;
                self.kept.insert(url, Kept { id: self.next, cover, used: self.now });
            }
        }
        let mut held: usize = self.kept.values().map(|k| k.cover.bgra.len()).sum();
        while held > KEPT {
            // Those of the last frame are still being drawn.
            let old = self.kept.iter().filter(|e| e.1.used + 1 < self.now).min_by_key(|e| e.1.used).map(|e| e.0.clone());
            let Some(k) = old.and_then(|url| self.kept.remove(&url)) else { break };
            held -= k.cover.bgra.len();
        }
    }

    /// The picture's number and pixels, or None while it is on its way.
    pub fn get(&mut self, url: &str, size: u32) -> Option<(i32, &Cover)> {
        let url = sized(url, size);
        if !self.kept.contains_key(&url) {
            if url.starts_with("https://") && self.asked.insert(url.clone()) {
                let _ = self.jobs.send((url, size));
            }
            return None;
        }
        let k = self.kept.get_mut(&url)?;
        k.used = self.now;
        Some((k.id, &k.cover))
    }

    pub fn by_id(&self, id: i32) -> Option<&Cover> {
        self.kept.values().find(|k| k.id == id).map(|k| &k.cover)
    }
}

/// Google's pictures come in any size, written at the end of the address. Spotify's come in three.
fn sized(url: &str, size: u32) -> String {
    const ALBUM: &str = "/image/ab67616d0000";
    if let Some(at) = url.find(ALBUM).map(|i| i + ALBUM.len()).filter(|at| (url.contains(".scdn.co/") || url.contains(".spotifycdn.com/")) && url.is_char_boundary(at + 4)) {
        return format!("{}{}{}", &url[..at], if size > 300 { "b273" } else { "1e02" }, &url[at + 4..]);
    }
    match url.rfind("=w") {
        Some(at) if url.contains("googleusercontent.com") || url.contains("ggpht.com") => format!("{}=w{size}-h{size}-l90-rj", &url[..at]),
        _ => url.to_string(),
    }
}

/// The middle square, as video pictures are wide.
fn square(c: Cover) -> Cover {
    let n = c.w.min(c.h);
    if c.w == c.h {
        return c;
    }
    let (x, y, w) = (((c.w - n) / 2) as usize, ((c.h - n) / 2) as usize, c.w as usize);
    let bgra = (y..y + n as usize).flat_map(|r| &c.bgra[(r * w + x) * 4..(r * w + x + n as usize) * 4]).copied().collect();
    Cover { w: n, h: n, bgra }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_pictures_lose_their_sides() {
        let px: Vec<u8> = (0..2).flat_map(|_| [1u8, 2, 3, 4]).flat_map(|v| [v; 4]).collect();
        let s = square(Cover { w: 4, h: 2, bgra: px });
        assert_eq!((s.w, s.h, s.bgra[0], s.bgra[4]), (2, 2, 2, 3));
    }

    #[test]
    fn pictures_are_limited_by_size_but_not_those_on_screen() {
        let mut t = Thumbs::new();
        let put = |t: &mut Thumbs, i: i32, used| {
            let cover = Cover { w: 512, h: 512, bgra: vec![0; 1 << 20] };
            t.kept.insert(i.to_string(), Kept { id: i, cover, used });
        };
        (0..20).for_each(|i| put(&mut t, i, i as u64));
        t.now = 100;
        t.arrive();
        assert_eq!(t.kept.len(), 14);
        assert!(!t.kept.contains_key("5") && t.kept.contains_key("6"));
        let now = t.now;
        (20..40).for_each(|i| put(&mut t, i, now));
        t.arrive();
        assert_eq!(t.kept.len(), 20);
        assert!((20..40).all(|i| t.kept.contains_key(&i.to_string())));
    }

    #[test]
    fn only_addresses_that_carry_a_size_change() {
        assert_eq!(sized("https://lh3.googleusercontent.com/a=w60-h60-l90-rj", 226), "https://lh3.googleusercontent.com/a=w226-h226-l90-rj");
        assert_eq!(sized("https://i.ytimg.com/vi/x/hq.jpg?s=w1", 226), "https://i.ytimg.com/vi/x/hq.jpg?s=w1");
        assert_eq!(sized("https://i.scdn.co/image/ab67616d00004851abc", 544), "https://i.scdn.co/image/ab67616d0000b273abc");
        assert_eq!(sized("https://image-cdn-ak.spotifycdn.com/image/ab67616d00004851abc", 544), "https://image-cdn-ak.spotifycdn.com/image/ab67616d0000b273abc");
        assert_eq!(sized("https://i.scdn.co/image/ab67616d0000", 544), "https://i.scdn.co/image/ab67616d0000");
    }
}
