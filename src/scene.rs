//! Whole-screen pictures: edge glow, night screen, and the album-art player.
use crate::config::{Palette, Rgb};
use crate::media::Command;
use crate::painter::{Align, Painter, rect};
use crate::styles::View;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::core::{PCWSTR, w};
use windows_numerics::Matrix3x2;

const UI: &str = "Segoe UI Variable Display";
pub const ICONS: &str = "Segoe Fluent Icons";
const CLOCK: Rgb = Rgb(0.60, 0.575, 0.535);

/// Light running around the screen border: two bright stretches chasing each other, with dark
/// between them. `level` (0..1) is the current loudness.
#[allow(clippy::too_many_arguments)]
pub fn glow(p: &mut Painter, w: f32, h: f32, t: f32, level: f32, thickness: f32, reach: f32, pal: Palette, alpha: f32) {
    let unit = h / 1080.0;
    let core = (1.0 + thickness * 9.0) * unit;
    let fall = (20.0 + reach * 130.0) * unit;
    let total = 2.0 * (w + h);
    let around = |d: f32| {
        let u = d / total;
        let wave = |speed: f32, phase: f32, width: f32| {
            let x = (u - t * speed + phase).rem_euclid(1.0) - 0.5;
            (-(x / width).powi(4)).exp()
        };
        let (a, b) = (wave(0.055, 0.0, 0.24), wave(0.085, 0.45, 0.15));
        let mix = 0.5 + 0.5 * ((u * 2.0 - t * 0.07) * std::f32::consts::TAU).sin();
        let on = (a.max(b * 0.8) * (0.55 + 0.6 * level)).min(1.0);
        (pal.glow_a.mix(pal.glow_b, mix), on * alpha)
    };
    // Each edge is drawn along +x with the glow falling inwards; the walk is clockwise.
    let m = |a, b, c, d, x, y| Matrix3x2 { M11: a, M12: b, M21: c, M22: d, M31: x, M32: y };
    let edges = [
        (w, 0.0, m(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)),
        (h, w, m(0.0, 1.0, -1.0, 0.0, w, 0.0)),
        (w, w + h, m(-1.0, 0.0, 0.0, -1.0, w, h)),
        (h, 2.0 * w + h, m(0.0, -1.0, 1.0, 0.0, 0.0, h)),
    ];
    for (len, from, matrix) in edges {
        const N: usize = 24;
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
    Night,
    Close,
}

/// (button, x, y, radius)
pub fn buttons(w: f32, h: f32) -> [(Button, f32, f32, f32); 5] {
    let (cx, y, r) = (w / 2.0, h * 0.86, h * 0.03);
    [
        (Button::Media(Command::Previous), cx - r * 3.0, y, r),
        (Button::Media(Command::Toggle), cx, y, r * 1.25),
        (Button::Media(Command::Next), cx + r * 3.0, y, r),
        (Button::Night, w - r * 5.0, y, r),
        (Button::Close, w - r * 2.4, y, r),
    ]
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
    playing: bool,
    mouse: (f32, f32),
    veil: f32,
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
    let r = h * 0.03 * 1.25;
    p.light(mouse, w, h, (h / 1080.0).max(1.0));
    p.behind(rect(0.0, h * 0.86 - r * 2.0, w, r * 4.0));
    for (b, x, y, r) in buttons(w, h) {
        let over = (mouse.0 - x).hypot(mouse.1 - y) < r;
        p.pane(rect(x - r, y - r, r * 2.0, r * 2.0), r, Rgb(0.09, 0.085, 0.08), 0.35, alpha);
        if over {
            p.circle(x, y, r, Rgb::WHITE, 0.14 * alpha);
        }
        let icon = match b {
            Button::Media(Command::Previous) => "\u{E892}",
            Button::Media(Command::Next) => "\u{E893}",
            Button::Media(Command::Toggle) if playing => "\u{E769}",
            Button::Media(Command::Toggle) => "\u{E768}",
            Button::Night => "\u{E708}",
            Button::Close => "\u{E711}",
        };
        let s = r * 0.8;
        // Icon glyphs span the em box: baseline sits at 1.02 em, their middle half an em above.
        p.text(icon, ICONS, x, y - s * 0.52, s, 400, Align::Center, Rgb::WHITE, 0.95 * alpha);
    }
}
