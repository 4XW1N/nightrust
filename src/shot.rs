//! `nightrust --shot <what> <seconds> <out.bmp> [lyricsfile.json [style]]`: renders one frame without
//! opening a window. `what` is a style name, `night`, `desktop`, `reveal`, `player:<image>`, `panel` or
//! `library:<items.json>`, whose songs and lists are shown as a search with the first song playing;
//! `library:<items.json>#<pixels>` scrolls down first. NIGHTRUST_MENU opens a song's menu there. NIGHTRUST_SPOTIFY chooses Spotify. NIGHTRUST_DESIGN and NIGHTRUST_EDGE choose
//! the look and the edge light by name.
use crate::config::{Config, Design, Edge, Palette, Rgb, Style};
use crate::look::Look;
use crate::lyrics::{Song, Status};
use crate::painter::{Painter, rect};
use crate::panel::{self, Info, Panel};
use crate::scene::{self, CoverArt};
use crate::styles::{self, View};
use std::error::Error;

pub fn run(args: &[String]) -> Result<(), Box<dyn Error>> {
    let [what, t, out, rest @ ..] = args else { return Err("usage: --shot <what> <seconds> <out.bmp> [lyrics]".into()) };
    let t: f32 = t.parse()?;
    let song = match rest.first() {
        Some(f) => {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f)?)?;
            v["lyricsfile"]
                .as_str()
                .and_then(Song::from_lyricsfile)
                .or_else(|| v["syncedLyrics"].as_str().and_then(Song::from_lrc))
                .ok_or("no lyrics in file")?
        }
        None => Song::demo(),
    };
    let mut p = Painter::new()?;
    let mut cfg = Config::default();
    let named = |key: &str| std::env::var(key).unwrap_or_default();
    if !named("NIGHTRUST_SPOTIFY").is_empty() {
        (cfg.service, cfg.spotify_built_in) = (crate::config::Service::Spotify, true);
    }
    if let Some(d) = Design::ALL.into_iter().find(|d| d.name().eq_ignore_ascii_case(&named("NIGHTRUST_DESIGN"))) {
        cfg.design = d;
    }
    if let Some(e) = Edge::ALL.into_iter().find(|e| e.name().eq_ignore_ascii_case(&named("NIGHTRUST_EDGE"))) {
        cfg.edge = e;
    }
    let pal = cfg.palette();
    let k = 1.5;
    let (w, h) = if what == "panel" { (panel::W * k, 1720.0 * k) } else if what.starts_with("library:") { (1200.0 * k, 760.0 * k) } else { (1920.0, 1080.0) };
    let target = p.offscreen(w as u32, h as u32)?;
    let night = View {
        cx: w / 2.0, cy: h * scene::NIGHT_LYRICS, w, h: h * 0.8, size: h * 0.085, alpha: 1.0, icons: true, shadow: false,
    };
    let glow = |p: &mut Painter, pal: Palette| scene::glow(p, w, h, t, 0.7, cfg.thickness, cfg.glow, cfg.edge, pal, 1.0);
    if let Some(path) = what.strip_prefix("player:") {
        let c = crate::media::decode(&std::fs::read(path)?)?;
        let sharp = p.image(c.w, c.h, &c.bgra)?;
        let soft = p.blurred(&sharp, c.w.min(c.h) as f32 * 0.035)?;
        let pal = Palette::from_cover(&c.bgra);
        let now = scene::Controls { playing: true, modes: Some((true, crate::config::Repeat::One)), at: 83.0, length: 214.0, seeks: true, held: true };
        p.begin(&target);
        scene::player(&mut p, w, h, Some(&CoverArt { sharp, soft }), "Title", "Artist", &now, (0.0, 0.0), 1.0, &Look::of(cfg.design, pal), 1.0);
        glow(&mut p, pal);
        let style = rest.get(1).and_then(|n| Style::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(n)));
        p.clip(rect(0.0, 0.0, w, h * scene::PLAYER_LYRICS_END));
        styles::draw(style.unwrap_or(cfg.style), &mut p, &song, t, scene::player_view(w, h, 1.0, true, 1.0), pal);
        p.unclip();
        p.end()?;
    } else if let Some(path) = what.strip_prefix("library:") {
        library(&mut p, &target, w / k, h / k, k, t, pal, cfg.design, path, &song)?;
    } else {
        p.begin(&target);
        match what.as_str() {
            "night" => {
                scene::night(&mut p, w, h, 1.0, 0.8);
                glow(&mut p, pal);
                styles::draw(cfg.style, &mut p, &song, t, night, pal);
            }
            "desktop" => {
                p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb(0.93, 0.94, 0.95), 1.0);
                glow(&mut p, pal);
                let size = h * 0.058;
                let v = View { cy: h * cfg.position, size, h: size * 7.0, shadow: true, ..night };
                styles::draw(cfg.style, &mut p, &song, t, v, pal);
            }
            "reveal" => {
                p.fill(rect(0.0, 0.0, w, h), 0.0, Look::of(cfg.design, pal).raised, 1.0);
                scene::reveal(&mut p, w, h, 1.0, t);
            }
            "panel" => {
                let info = Info {
                    title: "", artist: "", status: Status::Idle, song: &song, t, displays: 1, autostart: false,
                    update: crate::update::State::Unknown,
                };
                Panel::default().draw(&mut p, k, h / k, &mut cfg, pal, &info);
            }
            name => {
                let style = Style::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name)).ok_or("unknown style")?;
                p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb::BLACK, 1.0);
                styles::draw(style, &mut p, &song, t, night, pal);
            }
        }
        p.end()?;
    }
    let px = p.read(&target)?;
    let mut f = Vec::with_capacity(px.len() + 54);
    f.extend(b"BM");
    f.extend((px.len() as u32 + 54).to_le_bytes());
    f.extend([0; 4]);
    f.extend(54u32.to_le_bytes());
    f.extend(40u32.to_le_bytes());
    f.extend((w as i32).to_le_bytes());
    f.extend((-(h as i32)).to_le_bytes()); // negative: rows run top to bottom
    f.extend(1u16.to_le_bytes());
    f.extend(32u16.to_le_bytes());
    f.extend([0; 24]);
    f.extend(px);
    std::fs::write(out, f)?;
    Ok(())
}

/// The pointer rests on the second song, so the picture shows that too.
#[allow(clippy::too_many_arguments)]
fn library(
    p: &mut Painter, target: &windows::Win32::Graphics::Direct2D::ID2D1Bitmap1, w: f32, h: f32, k: f32, t: f32, pal: Palette,
    design: Design, path: &str, song: &Song,
) -> Result<(), Box<dyn Error>> {
    use crate::library::{Library, Thumbs, sung};
    use crate::music::{Kind, Load, Player, Shelf};
    let (path, scroll) = path.rsplit_once('#').and_then(|(p, n)| Some((p, n.parse().ok()?))).unwrap_or((path, 0.0));
    let shelves: Vec<Shelf> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let mut m = Player::new(0.7);
    (m.ready, m.playing) = (true, true);
    let first = shelves.first().and_then(|s| s.items.first()).cloned().ok_or("no songs in file")?;
    m.play_list(&shelves[0].items, 0);
    let state = serde_json::json!({ "type": "state", "state": 1, "id": first.id, "at": t, "length": first.duration });
    m.receive(&state.to_string());
    m.note.clear();
    let page = m.page_mut();
    (page.kind, page.load, page.shelves) = (Kind::Search("night".into()), Load::Done, shelves);
    let (mut l, mut thumbs) = (Library::default(), Thumbs::new());
    l.design = design;
    l.sung = sung(&song.lines);
    (l.input.x, l.input.y) = (400.0, 184.0);
    // Covers arrive while drawing.
    for n in 0..40 {
        l.input.menu = n == 25 && std::env::var_os("NIGHTRUST_MENU").is_some();
        // The first drawing does not know the page's length yet and would undo this.
        m.page_mut().scroll = scroll;
        thumbs.arrive(p);
        p.begin(target);
        l.draw(p, k, w, h, pal, &mut m, &mut thumbs, false);
        p.end()?;
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}
