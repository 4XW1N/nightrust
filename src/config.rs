//! Settings, colours and where they live on disk.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgb(pub f32, pub f32, pub f32);

impl Rgb {
    pub const WHITE: Rgb = Rgb(1.0, 1.0, 1.0);
    pub const BLACK: Rgb = Rgb(0.0, 0.0, 0.0);

    pub fn hex(s: &str) -> Option<Rgb> {
        let n = u32::from_str_radix(s.trim_start_matches('#'), 16).ok()?;
        let c = |shift: u32| ((n >> shift) & 255) as f32 / 255.0;
        Some(Rgb(c(16), c(8), c(0)))
    }
    pub fn mix(self, o: Rgb, k: f32) -> Rgb {
        let k = k.clamp(0.0, 1.0);
        Rgb(self.0 + (o.0 - self.0) * k, self.1 + (o.1 - self.1) * k, self.2 + (o.2 - self.2) * k)
    }
    pub fn hsv(h: f32, s: f32, v: f32) -> Rgb {
        let f = |n: f32| {
            let k = (n + h / 60.0) % 6.0;
            v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Rgb(f(5.0), f(3.0), f(1.0))
    }
}

/// The four colours everything is drawn from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    pub lyric: Rgb,
    pub accent: Rgb,
    pub glow_a: Rgb,
    pub glow_b: Rgb,
}

impl Palette {
    pub fn mix(self, o: Palette, k: f32) -> Palette {
        Palette {
            lyric: self.lyric.mix(o.lyric, k),
            accent: self.accent.mix(o.accent, k),
            glow_a: self.glow_a.mix(o.glow_a, k),
            glow_b: self.glow_b.mix(o.glow_b, k),
        }
    }

    /// Picks the most vivid hue of the cover, plus a second one if there is a clear runner-up.
    /// `px` is BGRA. Returns None for (nearly) greyscale covers.
    pub fn from_cover(px: &[u8]) -> Option<Palette> {
        let mut bins = [0f32; 24];
        for c in px.chunks_exact(4).step_by(7) {
            let (b, g, r) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            let d = max - min;
            if d < 0.12 {
                continue;
            }
            let h = if max == r {
                ((g - b) / d).rem_euclid(6.0)
            } else if max == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            bins[((h * 4.0) as usize).min(23)] += d * d;
        }
        let total: f32 = bins.iter().sum();
        if total < 0.002 * (px.len() / 28) as f32 {
            return None;
        }
        let best = |skip: Option<usize>| {
            (0..24usize)
                .filter(|&i| skip.is_none_or(|s| (i.abs_diff(s)).min(24 - i.abs_diff(s)) >= 3))
                .max_by(|&a, &b| bins[a].total_cmp(&bins[b]))
                .unwrap()
        };
        let a = best(None);
        let b = best(Some(a));
        let hue = |i: usize| i as f32 * 15.0 + 7.5;
        let second = if bins[b] > bins[a] * 0.25 { hue(b) } else { (hue(a) + 345.0) % 360.0 };
        Some(Palette {
            lyric: Rgb::hsv(hue(a), 0.38, 0.97),
            accent: Rgb::hsv(hue(a), 0.82, 0.72),
            glow_a: Rgb::hsv(hue(a), 0.80, 1.0),
            glow_b: Rgb::hsv(second, 0.88, 0.90),
        })
    }
}

/// (name, lyric, accent, glow a, glow b)
pub const PRESETS: [(&str, [&str; 4]); 6] = [
    ("Rose", ["F58C9A", "B3183F", "FF2E7A", "D8142E"]),
    ("Amber", ["FFC27A", "C2611B", "FF8A2B", "E0401C"]),
    ("Moss", ["B5D99C", "4E8A3C", "7FD858", "1F9E6E"]),
    ("Ice", ["A9D6F5", "2F7DB8", "4CB4FF", "2A5BE8"]),
    ("Bone", ["ECE6DA", "8C8478", "FFF1D6", "B9A88A"]),
    ("Iris", ["C9B6F2", "6A4FC0", "9A78FF", "D04CB4"]),
];

pub const FONTS: [(&str, &str); 6] = [
    ("Segoe", "Segoe UI Variable Display"),
    ("Bahnschrift", "Bahnschrift"),
    ("Georgia", "Georgia"),
    ("Trebuchet", "Trebuchet MS"),
    ("Consolas", "Consolas"),
    ("Arial", "Arial"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Style {
    Butter,
    Silk,
    Slot,
    Fisheye,
    Wall,
    Constellation,
    Code,
}

impl Style {
    pub const ALL: [Style; 7] =
        [Style::Butter, Style::Silk, Style::Slot, Style::Fisheye, Style::Wall, Style::Constellation, Style::Code];
    pub fn name(self) -> &'static str {
        match self {
            Style::Butter => "Butter",
            Style::Silk => "Silk",
            Style::Slot => "Slot machine",
            Style::Fisheye => "Fisheye",
            Style::Wall => "Wall",
            Style::Constellation => "Constellation",
            Style::Code => "Code",
        }
    }
}

/// Which player to follow.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Source {
    Any,
    Spotify,
    /// YouTube Music lives in a browser tab, which Windows only knows by the browser's name.
    YouTubeMusic,
}
pub const SOURCES: [(&str, Source); 3] =
    [("Any player", Source::Any), ("Spotify", Source::Spotify), ("YouTube Music", Source::YouTubeMusic)];


#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub source: Source,
    pub style: Style,
    pub show_lyrics: bool,
    pub show_glow: bool,
    pub match_album: bool,
    pub pulse: bool,
    pub icons: bool,
    pub keep_awake: bool,
    /// Open the night screen after `idle_minutes` without input while music plays.
    pub auto_night: bool,
    pub idle_minutes: u32,
    pub size: f32,
    /// Vertical position of the desktop overlay, 0 = top, 1 = bottom.
    pub position: f32,
    pub thickness: f32,
    pub glow: f32,
    pub offset: f32,
    pub display: usize,
    pub font: String,
    pub lyric_color: String,
    pub accent_color: String,
    pub glow_a: String,
    pub glow_b: String,
}

impl Default for Config {
    fn default() -> Self {
        let p = PRESETS[0].1;
        Config {
            source: Source::Any,
            style: Style::Butter,
            show_lyrics: true,
            show_glow: true,
            match_album: false,
            pulse: true,
            icons: true,
            keep_awake: true,
            auto_night: false,
            idle_minutes: 5,
            size: 1.0,
            position: 0.78,
            thickness: 0.4,
            glow: 0.6,
            offset: 0.0,
            display: 0,
            font: FONTS[0].1.into(),
            lyric_color: p[0].into(),
            accent_color: p[1].into(),
            glow_a: p[2].into(),
            glow_b: p[3].into(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("nightrust")
}

impl Config {
    pub fn load() -> Config {
        let path = data_dir().join("config.json");
        let Ok(text) = std::fs::read_to_string(&path) else { return Config::default() };
        match serde_json::from_str::<Config>(&text) {
            Ok(mut c) => {
                c.size = c.size.clamp(0.5, 1.8);
                c.position = c.position.clamp(0.1, 0.9);
                c.thickness = c.thickness.clamp(0.0, 1.0);
                c.glow = c.glow.clamp(0.0, 1.0);
                c.offset = c.offset.clamp(-3.0, 3.0);
                c
            }
            Err(_) => {
                // Keep a hand-edited file with a typo instead of silently overwriting it.
                let _ = std::fs::rename(&path, path.with_extension("json.bad"));
                Config::default()
            }
        }
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(data_dir().join("config.json"), s);
        }
    }
    pub fn palette(&self) -> Palette {
        let d = PRESETS[0].1;
        let get = |s: &str, d: &str| Rgb::hex(s).or(Rgb::hex(d)).unwrap();
        Palette {
            lyric: get(&self.lyric_color, d[0]),
            accent: get(&self.accent_color, d[1]),
            glow_a: get(&self.glow_a, d[2]),
            glow_b: get(&self.glow_b, d[3]),
        }
    }
}
