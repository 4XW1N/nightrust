//! Settings, colours and where they live on disk.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The most minutes the sleep timer can run: a whole day.
pub const LONGEST: u32 = 24 * 60;

/// NightRust cannot play with less memory than this, in MB.
pub const LEAST_MEMORY: u32 = 400;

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
    /// Hue in degrees and saturation, whatever the brightness.
    fn hue_sat(self) -> (f32, f32) {
        let Rgb(r, g, b) = self;
        let (max, d) = (r.max(g).max(b), r.max(g).max(b) - r.min(g).min(b));
        if d <= 0.0 {
            return (0.0, 0.0);
        }
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h * 60.0, d / max)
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
    /// `px` is BGRA. (Nearly) greyscale covers give soft whites.
    pub fn from_cover(px: &[u8]) -> Palette {
        let mut bins = [0f32; 24];
        let mut sums = [Rgb::BLACK; 24];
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
            let i = ((h * 4.0) as usize).min(23);
            bins[i] += d * d;
            let c = &mut sums[i];
            *c = Rgb(c.0 + r * d * d, c.1 + g * d * d, c.2 + b * d * d);
        }
        let total: f32 = bins.iter().sum();
        if total < 0.002 * (px.len() / 28) as f32 {
            return Palette {
                lyric: Rgb(0.93, 0.93, 0.94),
                accent: Rgb(0.52, 0.52, 0.54),
                glow_a: Rgb(0.92, 0.92, 0.95),
                glow_b: Rgb(0.58, 0.58, 0.62),
            };
        }
        let best = |skip: Option<usize>| {
            (0..24usize)
                .filter(|&i| skip.is_none_or(|s| (i.abs_diff(s)).min(24 - i.abs_diff(s)) >= 3))
                .max_by(|&a, &b| bins[a].total_cmp(&bins[b]))
                .unwrap()
        };
        let a = best(None);
        let b = best(Some(a));
        // The cover's own hue and strength, only made bright enough to glow.
        let (h, s) = sums[a].hue_sat();
        let (h2, s2) = if bins[b] > bins[a] * 0.25 { sums[b].hue_sat() } else { ((h + 345.0) % 360.0, s) };
        Palette {
            lyric: Rgb::hsv(h, (s * 0.5).clamp(0.15, 0.38), 0.97),
            accent: Rgb::hsv(h, s.clamp(0.3, 0.82), 0.72),
            glow_a: Rgb::hsv(h, s.clamp(0.35, 0.9), 1.0),
            glow_b: Rgb::hsv(h2, s2.clamp(0.4, 0.9), 0.9),
        }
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
    // The removed Slot machine style may still be in a saved config; without this it would not load.
    #[serde(alias = "Slot")]
    Butter,
    Silk,
    Fisheye,
    Wall,
    Constellation,
    Code,
}

impl Style {
    pub const ALL: [Style; 6] =
        [Style::Butter, Style::Silk, Style::Fisheye, Style::Wall, Style::Constellation, Style::Code];
    pub fn name(self) -> &'static str {
        match self {
            Style::Butter => "Butter",
            Style::Silk => "Silk",
            Style::Fisheye => "Fisheye",
            Style::Wall => "Wall",
            Style::Constellation => "Constellation",
            Style::Code => "Code",
        }
    }
}

/// The looks of the interface.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Design {
    #[default]
    Glass,
    /// Material 3 Expressive, with colours from the cover.
    Expressive,
    /// Flat, as before there was glass.
    Legacy,
}
#[allow(dead_code)] // The setup shares this file but has no use for them.
impl Design {
    pub const ALL: [Design; 3] = [Design::Glass, Design::Expressive, Design::Legacy];
    pub fn name(self) -> &'static str {
        match self {
            Design::Glass => "Liquid glass",
            Design::Expressive => "Expressive",
            Design::Legacy => "Legacy",
        }
    }
}

/// How the light along the edges of the screen moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Edge {
    /// Two bright stretches chasing each other.
    #[default]
    Chase,
    /// All of it rises and fades together.
    Breathe,
    /// Two short lights with long tails.
    Comet,
    /// Crests flowing around.
    Waves,
    /// Points that twinkle, each in its own time.
    Sparkle,
    /// Lights running both ways, brightest where they meet.
    Cross,
}
#[allow(dead_code)] // The setup shares this file but has no use for them.
impl Edge {
    pub const ALL: [Edge; 6] = [Edge::Chase, Edge::Breathe, Edge::Comet, Edge::Waves, Edge::Sparkle, Edge::Cross];
    pub fn name(self) -> &'static str {
        match self {
            Edge::Chase => "Chase",
            Edge::Breathe => "Breathe",
            Edge::Comet => "Comet",
            Edge::Waves => "Waves",
            Edge::Sparkle => "Sparkle",
            Edge::Cross => "Cross",
        }
    }
}

/// What happens at the end of a song and of the queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    /// The queue starts over.
    All,
    /// The song starts over.
    One,
}

/// The music service shown in the window.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Service {
    Spotify,
    YouTubeMusic,
}
pub const SERVICES: [(&str, Service); 2] = [("Spotify", Service::Spotify), ("YouTube Music", Service::YouTubeMusic)];

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::Spotify => "Spotify",
            Service::YouTubeMusic => "YouTube Music",
        }
    }
    pub fn home(self) -> &'static str {
        match self {
            Service::Spotify => "https://open.spotify.com/",
            Service::YouTubeMusic => "https://music.youtube.com/",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub service: Service,
    /// Play Spotify through NightRust's own interface instead of showing Spotify's page.
    pub spotify_built_in: bool,
    /// Let Spotify's hidden page load its check for robots, which takes about 25 MB.
    pub spotify_check: bool,
    /// Ask Spotify for lists directly instead of reading them from its hidden page (direct.rs).
    pub spotify_direct: bool,
    /// On the phone: browse and play Spotify in NightRust. Without it Spotify's own app is used.
    pub spotify_here: bool,
    /// Also show lyrics for music playing outside NightRust, such as in a browser.
    pub follow_others: bool,
    /// Run the bundled ad blocker in the built-in player.
    pub block_ads: bool,
    /// Volume of the built-in YouTube Music player, 0..1.
    pub volume: f32,
    /// How the queue of the built-in player goes on.
    pub shuffle: bool,
    pub repeat: Repeat,
    /// How long the sleep timer runs, in minutes.
    pub sleep_minutes: u32,
    /// The most memory NightRust and its web view may hold together, in MB. Chosen in the setup.
    pub memory_limit: u32,
    /// Run the version written in Blood instead of the one written in Rust. Only for Windows.
    pub blood: bool,
    /// Whether the version written in Blood follows the cover. Kept here so that saving does not lose it.
    pub blood_match: bool,
    /// Look for a new version once a day.
    pub check_updates: bool,
    /// Movement in the interface. Until chosen here, as set in Windows.
    pub animations: bool,
    pub style: Style,
    pub show_lyrics: bool,
    pub show_glow: bool,
    /// On a phone: the edge light and lyrics over other apps.
    pub over_apps: bool,
    pub over_lyrics: bool,
    /// Seconds they stay after the music is paused.
    pub over_stay: f32,
    pub match_album: bool,
    pub pulse: bool,
    pub icons: bool,
    /// How the interface looks.
    pub design: Design,
    pub edge: Edge,
    /// How `design` was saved before there were three; only read.
    #[serde(skip_serializing)]
    material_you: bool,
    pub keep_awake: bool,
    /// Open the full-screen player after `idle_minutes` without input while music plays.
    pub auto_player: bool,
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
            service: Service::YouTubeMusic,
            spotify_built_in: false,
            spotify_check: false,
            spotify_direct: false,
            spotify_here: true,
            follow_others: true,
            block_ads: true,
            volume: 1.0,
            shuffle: false,
            repeat: Repeat::Off,
            sleep_minutes: 30,
            memory_limit: LEAST_MEMORY,
            blood: false,
            blood_match: true,
            check_updates: true,
            #[cfg(windows)]
            animations: crate::motion::wanted_by_windows(),
            #[cfg(not(windows))]
            animations: true,
            style: Style::Butter,
            show_lyrics: true,
            show_glow: true,
            over_apps: false,
            over_lyrics: true,
            over_stay: 5.0,
            match_album: true,
            pulse: true,
            icons: true,
            design: Design::Glass,
            edge: Edge::Chase,
            material_you: false,
            keep_awake: true,
            auto_player: true,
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
    // Tests must never touch the settings of the NightRust in use.
    if cfg!(test) {
        return std::env::temp_dir().join("nightrust-tests");
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("nightrust")
}

impl Config {
    pub fn load() -> Config {
        Config::read(&data_dir().join("config.json"))
    }
    fn read(path: &std::path::Path) -> Config {
        // While another copy saves, the file can be out of reach for a moment.
        let mut tries = 0;
        let text = loop {
            match std::fs::read_to_string(path) {
                Ok(text) => break text,
                Err(e) if e.kind() != std::io::ErrorKind::NotFound && tries < 20 => tries += 1,
                Err(_) => return Config::default(),
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        match serde_json::from_str::<Config>(&text) {
            Ok(mut c) => {
                if std::mem::take(&mut c.material_you) {
                    c.design = Design::Expressive;
                }
                c.volume = c.volume.clamp(0.0, 1.0);
                c.memory_limit = c.memory_limit.max(LEAST_MEMORY);
                c.size = c.size.clamp(0.5, 1.8);
                c.position = c.position.clamp(0.1, 0.9);
                c.thickness = c.thickness.clamp(0.0, 1.0);
                c.glow = c.glow.clamp(0.0, 1.0);
                c.offset = c.offset.clamp(-3.0, 3.0);
                c.over_stay = c.over_stay.clamp(0.0, 30.0);
                c.sleep_minutes = c.sleep_minutes.clamp(1, LONGEST);
                c
            }
            Err(_) => {
                // Keep a hand-edited file with a typo instead of silently overwriting it.
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                Config::default()
            }
        }
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        self.write(&data_dir().join("config.json"));
    }
    fn write(&self, path: &std::path::Path) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            // Written beside it and then swapped in, so nobody ever reads half a file.
            let new = path.with_extension(format!("json.{}", std::process::id()));
            if std::fs::write(&new, &s).is_err() {
                return;
            }
            for _ in 0..20 {
                if std::fs::rename(&new, path).is_ok() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let _ = std::fs::remove_file(&new);
            let _ = std::fs::write(path, s);
        }
    }
    /// Whether NightRust draws the player itself and keeps the service's page hidden.
    pub fn built_in(&self) -> bool {
        self.service == Service::YouTubeMusic || self.spotify_built_in
    }
    /// Whether lists come from Spotify directly. Never with Spotify's own page on show.
    pub fn direct(&self) -> bool {
        self.service == Service::Spotify && self.spotify_built_in && self.spotify_direct
    }
    /// What the engine keeps out: adverts, or in Spotify's hidden page its check for robots.
    pub fn blocks(&self) -> bool {
        if self.service == Service::Spotify && self.spotify_built_in { !self.spotify_check } else { self.block_ads }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_being_read_while_they_are_saved() {
        let dir = std::env::temp_dir().join(format!("nightrust-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mine = Config { memory_limit: 777, ..Config::default() };
        mine.write(&path);
        let done = std::sync::atomic::AtomicBool::new(false);
        let lost = std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..1500 {
                    mine.write(&path);
                }
                done.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            let mut lost = 0;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                lost += (Config::read(&path).memory_limit != 777) as u32;
            }
            lost
        });
        let bad = path.with_extension("json.bad").exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(lost == 0 && !bad, "{lost} readings lost the settings, set aside: {bad}");
    }

    #[test]
    fn the_design_is_kept() {
        for d in Design::ALL {
            let text = serde_json::to_string(&Config { design: d, ..Config::default() }).unwrap();
            assert!(!text.contains("material_you"));
            assert_eq!(serde_json::from_str::<Config>(&text).unwrap().design, d);
        }
        let old: Config = serde_json::from_str(r#"{"material_you":true}"#).unwrap();
        assert!(old.material_you && old.design == Design::Glass);
    }

    #[test]
    fn colours_come_from_the_cover() {
        let cover = |b: u8, g: u8, r: u8| Palette::from_cover(&[b, g, r, 255].repeat(4096));
        let (h, s) = cover(30, 60, 200).glow_a.hue_sat();
        assert!((h - 10.6).abs() < 1.0 && s > 0.8, "{h} {s}");
        // A muted cover gives a muted glow.
        let (h, s) = cover(150, 120, 90).glow_a.hue_sat();
        assert!((h - 210.0).abs() < 1.0 && s < 0.5, "{h} {s}");
        for grey in [0, 128, 255] {
            assert!(cover(grey, grey, grey).glow_a.hue_sat().1 < 0.1);
        }
    }

    #[test]
    fn config_with_the_removed_style_still_loads() {
        let c: Config = serde_json::from_str(r#"{"style": "Slot", "size": 1.4}"#).unwrap();
        assert!(c.style == Style::Butter && c.size == 1.4);
    }
}
