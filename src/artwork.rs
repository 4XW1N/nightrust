//! Finds a large version of the small cover Windows passes along, in Apple's public music catalogue.
use crate::lyrics::{self, Track};
use crate::media::{Cover, decode};
use serde::Deserialize;

#[derive(Deserialize)]
struct Reply {
    results: Vec<Item>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Item {
    track_name: String,
    artist_name: String,
    track_time_millis: f32,
    artwork_url100: String,
}

const GRID: usize = 12;
/// Average difference per channel, out of 255, below which two covers are the same picture.
const SAME: f32 = 16.0;

/// A tiny version of the middle square, for comparing pictures of different sizes.
fn signature(c: &Cover) -> Vec<f32> {
    let side = c.w.min(c.h) as usize;
    let (x0, y0) = ((c.w as usize - side) / 2, (c.h as usize - side) / 2);
    let mut out = Vec::with_capacity(GRID * GRID * 3);
    for gy in 0..GRID {
        for gx in 0..GRID {
            let span = |g: usize| (g * side / GRID)..((g + 1) * side / GRID).max(g * side / GRID + 1);
            let (mut sum, mut n) = ([0f32; 3], 0f32);
            for y in span(gy) {
                for x in span(gx) {
                    let i = ((y0 + y) * c.w as usize + x0 + x) * 4;
                    for k in 0..3 {
                        sum[k] += c.bgra[i + k] as f32;
                    }
                    n += 1.0;
                }
            }
            out.extend(sum.map(|v| v / n));
        }
    }
    out
}

fn difference(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32
}

/// Fetches one picture.
pub fn download(url: &str) -> Result<Cover, String> {
    let bytes = lyrics::agent().get(url).call().and_then(|mut r| r.body_mut().read_to_vec()).map_err(|e| e.to_string())?;
    decode(&bytes).map_err(|e| e.to_string())
}

/// Blocking lookup. `Err` means the network failed, `Ok(None)` that there is nothing better.
pub fn fetch(raw: &Track, small: Option<&Cover>) -> Result<Option<Cover>, String> {
    let t = lyrics::normalize(raw);
    let agent = lyrics::agent();
    let picture = |url: &str| -> Result<Cover, String> {
        let bytes = agent.get(url).call().and_then(|mut r| r.body_mut().read_to_vec()).map_err(|e| e.to_string())?;
        decode(&bytes).map_err(|e| e.to_string())
    };
    let term = format!("{} {}", t.title, lyrics::main_artist(&t.artist));
    let body = agent
        .get("https://itunes.apple.com/search")
        .query_pairs([("term", term.as_str()), ("media", "music"), ("entity", "song"), ("limit", "15")])
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| e.to_string())?;
    let mut items = serde_json::from_str::<Reply>(&body).map_err(|e| e.to_string())?.results;

    let (title, artist) = (lyrics::simplify(&t.title), lyrics::simplify(lyrics::main_artist(&t.artist)));
    if title.is_empty() || artist.is_empty() {
        return Ok(None);
    }
    items.retain(|i| !i.artwork_url100.is_empty() && lyrics::simplify(&i.track_name).contains(&title));
    // The same song and artist at the same length, whatever its cover looks like.
    let exact = |i: &Item| {
        lyrics::simplify(&lyrics::clean_title(&i.track_name)) == title
            && lyrics::simplify(&i.artist_name).contains(&artist)
            && t.duration > 1.0
            && (i.track_time_millis / 1000.0 - t.duration).abs() < lyrics::CLOSE
    };
    let mut pick = items.iter().find(|i| exact(i)).map(|i| i.artwork_url100.clone());

    // Singles, albums and reissues differ, so prefer the one that looks like the player's own.
    if let Some(small) = small {
        let want = signature(small);
        let mut urls: Vec<&str> = items.iter().map(|i| i.artwork_url100.as_str()).collect();
        urls.sort();
        urls.dedup();
        let scores: Vec<(f32, &str)> = std::thread::scope(|s| {
            let jobs: Vec<_> = urls
                .iter()
                .map(|&u| {
                    let (picture, want) = (&picture, &want);
                    s.spawn(move || {
                        crate::media::com_init();
                        picture(u).ok().map(|c| (difference(&signature(&c), want), u))
                    })
                })
                .collect();
            jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
        });
        if let Some((d, u)) = scores.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))
            && d < SAME
        {
            pick = Some(u.to_string());
        }
    }
    let Some(url) = pick else { return Ok(None) };
    let big = picture(&url.replace("100x100bb", "1000x1000bb"))?;
    // Never swap in something smaller than what is already there.
    Ok(Some(big).filter(|b| small.is_none_or(|s| b.w.min(b.h) > s.w.min(s.h))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_card(w: u32, h: u32, flip: bool) -> Cover {
        let side = w.min(h) as f32;
        let (x0, y0) = ((w as f32 - side) / 2.0, (h as f32 - side) / 2.0);
        let mut bgra = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let (u, v) = ((x as f32 - x0) / side, (y as f32 - y0) / side);
                let u = if flip { 1.0 - u } else { u };
                bgra.extend([(u * 255.0) as u8, (v * 255.0) as u8, 90, 255]);
            }
        }
        Cover { w, h, bgra }
    }

    #[test]
    fn same_picture_at_other_sizes() {
        let a = signature(&test_card(120, 120, false));
        assert!(difference(&a, &signature(&test_card(600, 600, false))) < 4.0);
        // Video thumbnails are wide, with the cover in the middle.
        assert!(difference(&a, &signature(&test_card(320, 180, false))) < 4.0);
        assert!(difference(&a, &signature(&test_card(120, 120, true))) > SAME);
    }

    /// Needs the network: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn finds_real_covers() {
        crate::media::com_init();
        for (title, artist, duration) in [
            ("Lover Girl", "Laufey", 164.0),
            ("From The Start", "Laufey", 169.0),
            ("Counting Stars", "OneRepublic", 257.0),
            ("Blinding Lights", "The Weeknd", 200.0),
        ] {
            let t = Track { title: title.into(), artist: artist.into(), duration, ..Default::default() };
            let c = fetch(&t, None).unwrap().unwrap();
            println!("{title}: {}x{}", c.w, c.h);
            assert!(c.w >= 1000);
        }
    }
}
