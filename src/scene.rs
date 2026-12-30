//! Whole-screen pictures: edge glow, night screen, and the album-art player.
use crate::config::{Edge, Palette, Repeat, Rgb};
use crate::look::{EDGE_STEPS, Look, edge_light};
use crate::media::Command;
use crate::painter::{Align, Painter, rect};
use crate::styles::View;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::core::{PCWSTR, w};
use windows_numerics::Matrix3x2;

/// The logo reveal `t` seconds in, over everything, on a display scaled by `k`.
pub fn reveal(p: &mut Painter, w: f32, h: f32, k: f32, t: f32) {
    p.fade(1.0 - crate::reveal::handover(t));
    p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb::BLACK, 1.0);
    // In steps of four pixels, for which the letters are drawn at their very size.
    let size = ((w.min(h) * 0.09).clamp(40.0 * k, 96.0 * k) / 4.0).round() * 4.0;
    crate::reveal::logo(p, w / 2.0, h / 2.0, size, w.min(h) * 0.62, t, crate::look::TEXT);
    p.unfade();
}

const UI: &str = "Segoe UI Variable Display";
pub const ICONS: &str = "Segoe Fluent Icons";
const CLOCK: Rgb = Rgb(0.60, 0.575, 0.535);

/// Light around the screen border, moving as `edge` says. `level` (0..1) is the current loudness.
#[allow(clippy::too_many_arguments)]
pub fn glow(p: &mut Painter, w: f32, h: f32, t: f32, level: f32, thickness: f32, reach: f32, edge: Edge, pal: Palette, alpha: f32) {
    let unit = h / 1080.0;
    let core = (1.0 + thickness * 9.0) * unit;
    let fall = (20.0 + reach * 130.0) * unit;
    glow_in(p, rect(0.0, 0.0, w, h), t, level, core, fall, edge, pal, alpha);
}

/// The same light inside any box, with its bright line `core` wide and fading over `fall`.
#[allow(clippy::too_many_arguments)]
pub fn glow_in(p: &mut Painter, area: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, t: f32, level: f32, core: f32, fall: f32, edge: Edge, pal: Palette, alpha: f32) {
    let (left, top, w, h) = (area.left, area.top, area.right - area.left, area.bottom - area.top);
    let total = 2.0 * (w + h);
    let around = |d: f32| {
        let (mix, on) = edge_light(edge, d / total, t, level);
        (pal.glow_a.mix(pal.glow_b, mix), on * alpha)
    };
    // Each edge is drawn along +x with the glow falling inwards; the walk is clockwise.
    let m = |a, b, c, d, x, y| Matrix3x2 { M11: a, M12: b, M21: c, M22: d, M31: left + x, M32: top + y };
    let edges = [
        (w, 0.0, m(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)),
        (h, w, m(0.0, 1.0, -1.0, 0.0, w, 0.0)),
        (w, w + h, m(-1.0, 0.0, 0.0, -1.0, w, h)),
        (h, 2.0 * w + h, m(0.0, -1.0, 1.0, 0.0, 0.0, h)),
    ];
    for (len, from, matrix) in edges {
        const N: usize = EDGE_STEPS;
        let stops: Vec<_> = (0..=N)
            .map(|i| {
                let u = i as f32 / N as f32;
                let (c, a) = around(from + u * len);
                (u, c, a)
            })
            .collect();
        p.transform(matrix);
        p.glow_edge(len, core, fall, &stops);
    }
    p.reset();
}

fn now(date: bool) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe {
        if date {
            GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), None, w!("ddd MMM d"), Some(&mut buf), PCWSTR::null())
        } else {
            // Follows the 12/24-hour preference; the marker is dropped as on a lock screen.
            GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS | TIME_NOTIMEMARKER, None, PCWSTR::null(), Some(&mut buf))
        }
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]).trim().to_string()
}

/// Black, with a clock like a lock screen. Lyrics go on top at `NIGHT_LYRICS`.
pub fn night(p: &mut Painter, w: f32, h: f32, alpha: f32, hint: f32) {
    p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb::BLACK, alpha);
    p.text(&now(true), UI, w / 2.0, h * 0.095, h * 0.026, 600, Align::Center, CLOCK, alpha);
    p.text(&now(false), UI, w / 2.0, h * 0.112, h * 0.125, 600, Align::Center, CLOCK, alpha);
    p.text("Esc to leave", UI, w / 2.0, h * 0.93, h * 0.016, 500, Align::Center, CLOCK, alpha * hint);
}
pub const NIGHT_LYRICS: f32 = 0.55;

pub struct CoverArt {
    pub sharp: ID2D1Bitmap1,
    pub soft: ID2D1Bitmap1,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Media(Command),
    Shuffle,
    Repeat,
    Night,
    Close,
}

/// What the buttons and the progress bar of the full-screen player show.
#[derive(Clone, Copy, Default)]
pub struct Controls {
    pub playing: bool,
    /// Shuffle and repeat, which only our own player has.
    pub modes: Option<(bool, Repeat)>,
    pub at: f32,
    /// Zero while it is not known; then there is no bar.
    pub length: f32,
    pub seeks: bool,
    /// The bar is being dragged.
    pub held: bool,
}

/// The progress bar of the full-screen player: its left end, its middle line, and its width.
pub fn progress(w: f32, h: f32) -> (f32, f32, f32) {
    let wide = w.min(h) * 0.62;
    ((w - wide) / 2.0, h * 0.932, wide)
}
/// How far along the bar this point is, 0..1, if it is on it.
pub fn on_progress(w: f32, h: f32, x: f32, y: f32) -> Option<f32> {
    let (left, mid, wide) = progress(w, h);
    let near = h * 0.016;
    ((y - mid).abs() < near && x > left - near && x < left + wide + near).then(|| ((x - left) / wide).clamp(0.0, 1.0))
}

/// (button, x, y, radius)
pub fn buttons(w: f32, h: f32, modes: bool) -> Vec<(Button, f32, f32, f32)> {
    let (cx, y, r) = (w / 2.0, h * 0.86, w.min(h) * 0.03);
    let mut all = vec![
        (Button::Media(Command::Previous), cx - r * 3.0, y, r),
        (Button::Media(Command::Toggle), cx, y, r * 1.25),
        (Button::Media(Command::Next), cx + r * 3.0, y, r),
        (Button::Night, w - r * 5.0, y, r),
        (Button::Close, w - r * 2.4, y, r),
    ];
    if modes {
        all.push((Button::Shuffle, cx - r * 5.6, y, r));
        all.push((Button::Repeat, cx + r * 5.6, y, r));
    }
    all
}

/// Where lyrics go in the player: on the cover, clear of the title below.
pub fn player_view(w: f32, h: f32, scale: f32, icons: bool, alpha: f32) -> View {
    View {
        cx: w / 2.0,
        cy: h * 0.38,
        w: w.min(h) * 0.94,
        h: h * 0.66,
        size: h * 0.07 * scale,
        alpha,
        icons,
        shadow: true,
    }
}
/// Lyrics are cut off here so large text never covers the title.
pub const PLAYER_LYRICS_END: f32 = 0.72;

/// The cover filling the height, its reflection dissolving to either side. `veil` (0..1) darkens
/// the cover so lyrics on top of it stay readable.
#[allow(clippy::too_many_arguments)]
pub fn player(
    p: &mut Painter,
    w: f32,
    h: f32,
    cover: Option<&CoverArt>,
    title: &str,
    artist: &str,
    now: &Controls,
    mouse: (f32, f32),
    veil: f32,
    look: &Look,
    alpha: f32,
) {
    p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb::BLACK, alpha);
    if let Some(c) = cover {
        let s = unsafe { c.sharp.GetPixelSize() };
        // Video thumbnails are wide; crop them to a square by drawing past the clip.
        let k = h / s.width.min(s.height) as f32;
        let (iw, ih) = (s.width as f32 * k, s.height as f32 * k);
        let side = h.min(w);
        let x0 = (w - side) / 2.0;
        let area = |x: f32| rect(x + (side - iw) / 2.0, (h - ih) / 2.0, iw, ih);
        for (mirror, clip) in [(x0, rect(0.0, 0.0, x0, h)), (x0 + side, rect(x0 + side, 0.0, w - x0 - side, h))] {
            p.clip(clip);
            p.transform(Matrix3x2 { M11: -1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 2.0 * mirror, M32: 0.0 });
            p.draw_bitmap(&c.soft, area(x0), alpha);
            p.reset();
            p.unclip();
        }
        p.clip(rect(x0, 0.0, side, h));
        p.draw_bitmap(&c.sharp, area(x0), alpha);
        p.unclip();
        let b = Rgb::BLACK;
        p.fill(rect(0.0, 0.0, w, h), 0.0, b, 0.5 * veil * alpha);
        p.fill_gradient(rect(0.0, 0.0, x0, h), (0.0, 0.0), (x0, 0.0), &[(0.0, b, alpha), (0.35, b, 0.8 * alpha), (1.0, b, 0.25 * alpha)]);
        p.fill_gradient(rect(x0 + side, 0.0, x0, h), (w, 0.0), (w - x0, 0.0), &[(0.0, b, alpha), (0.35, b, 0.8 * alpha), (1.0, b, 0.25 * alpha)]);
        p.fill_gradient(rect(0.0, h * 0.5, w, h * 0.5), (0.0, h * 0.5), (0.0, h), &[(0.0, b, 0.0), (0.55, b, 0.6 * alpha), (1.0, b, 0.92 * alpha)]);
    }
    let title = if title.is_empty() { "Nothing playing" } else { title };
    let size = (h * 0.034).min(h * 0.034 * w * 0.8 / p.text_width(title, UI, h * 0.034, 700).max(1.0));
    p.text(title, UI, w / 2.0, h * 0.735, size, 700, Align::Center, Rgb::WHITE, alpha);
    p.text(artist, UI, w / 2.0, h * 0.778, h * 0.02, 500, Align::Center, Rgb::WHITE, 0.72 * alpha);
    let playing = now.playing;
    let r = w.min(h) * 0.03 * 1.25;
    if !look.you && !look.flat {
        p.light(mouse, w, h, (h / 1080.0).max(1.0));
        p.behind(rect(0.0, h * 0.86 - r * 2.0, w, r * 4.0));
    }
    for (b, x, y, r) in buttons(w, h, now.modes.is_some()) {
        let over = (mouse.0 - x).hypot(mouse.1 - y) < r;
        let area = rect(x - r, y - r, r * 2.0, r * 2.0);
        let ground = Rgb(0.09, 0.085, 0.08);
        let main = matches!(b, Button::Media(Command::Toggle));
        // Expressive's play button is squarer while a song plays.
        let corner = if look.you && main && playing { r * 0.56 } else { r };
        let lit = match (b, now.modes) {
            (Button::Shuffle, Some((on, _))) => on,
            (Button::Repeat, Some((_, repeat))) => repeat != Repeat::Off,
            _ => false,
        };
        let ink = match (look.you, main || lit) {
            (false, _) if lit => look.accent,
            (true, true) => look.on_main,
            (true, false) => look.on_pick,
            _ => Rgb::WHITE,
        };
        if look.you {
            p.fill(area, corner, if main || lit { look.main } else { look.pick }, alpha);
        } else if look.flat {
            p.circle(x, y, r, ground, 0.72 * alpha);
        } else {
            p.pane(area, r, ground, 0.35, alpha);
        }
        if over {
            p.fill(area, corner, ink, 0.14 * alpha);
        }
        let icon = match b {
            Button::Media(Command::Previous) => "\u{E892}",
            Button::Media(Command::Next) => "\u{E893}",
            Button::Media(Command::Toggle) if playing => "\u{E769}",
            Button::Media(_) => "\u{E768}",
            Button::Shuffle => "\u{E8B1}",
            Button::Repeat if now.modes.is_some_and(|m| m.1 == Repeat::One) => "\u{E8ED}",
            Button::Repeat => "\u{E8EE}",
            Button::Night => "\u{E708}",
            Button::Close => "\u{E711}",
        };
        let s = r * 0.8;
        // Icon glyphs span the em box: baseline sits at 1.02 em, their middle half an em above.
        p.text(icon, ICONS, x, y - s * 0.52, s, 400, Align::Center, ink, 0.95 * alpha);
        if lit {
            p.circle(x, y + r * 0.68, r * 0.07, ink, 0.95 * alpha);
        }
    }
    if now.length > 0.0 {
        let (left, mid, wide) = progress(w, h);
        let done = (now.at / now.length).clamp(0.0, 1.0);
        let near = now.seeks && (now.held || on_progress(w, h, mouse.0, mouse.1).is_some());
        let thick = h * if near { 0.0065 } else { 0.0045 };
        let color = if look.you { look.main } else { Rgb::WHITE };
        p.fill(rect(left, mid - thick / 2.0, wide, thick), thick / 2.0, Rgb::WHITE, 0.24 * alpha);
        p.fill(rect(left, mid - thick / 2.0, (wide * done).max(thick), thick), thick / 2.0, color, 0.95 * alpha);
        if near {
            p.circle(left + wide * done, mid, h * 0.0085, color, alpha);
        }
        let size = h * 0.0155;
        for (secs, x, side) in [(now.at.min(now.length), left - size, Align::Right), (now.length, left + wide + size, Align::Left)] {
            p.text(&clock(secs), UI, x, mid - size * 0.68, size, 500, side, Rgb::WHITE, 0.72 * alpha);
        }
    }
}

/// A place in a song, as minutes and seconds.
pub fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_screen_buttons_never_overlap() {
        for (w, h) in [(1920.0, 1080.0), (3840.0, 2160.0), (1080.0, 1920.0), (1280.0, 1024.0), (3440.0, 1440.0)] {
            let all = buttons(w, h, true);
            for (n, a) in all.iter().enumerate() {
                assert!(a.1 - a.3 > 0.0 && a.1 + a.3 < w, "{:?} is off a {w}x{h} display", a.0);
                assert!(on_progress(w, h, a.1, a.2 + a.3).is_none(), "{:?} is on the bar", a.0);
                for b in &all[n + 1..] {
                    assert!((a.1 - b.1).hypot(a.2 - b.2) > a.3 + b.3, "{:?} and {:?} at {w}x{h}", a.0, b.0);
                }
            }
        }
    }

    #[test]
    fn the_bar_gives_the_place_under_the_mouse() {
        let (left, mid, wide) = progress(1920.0, 1080.0);
        assert_eq!(on_progress(1920.0, 1080.0, left, mid), Some(0.0));
        assert_eq!(on_progress(1920.0, 1080.0, left + wide * 0.5, mid), Some(0.5));
        assert_eq!(on_progress(1920.0, 1080.0, left + wide + 1.0, mid), Some(1.0));
        assert_eq!(on_progress(1920.0, 1080.0, left + wide * 0.5, mid - 60.0), None);
    }
}
