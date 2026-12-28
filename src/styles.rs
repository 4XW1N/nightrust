//! Lyric styles. Each is a pure function of song time, so seeking and pausing just work.
use crate::config::{Palette, Rgb, Style};
use crate::lyrics::{visual_order, Line, Song, Word};
use crate::painter::{Align, LINE_H, Painter};

/// Where and how big to draw. `size` is the font size, (cx, cy) the centre of the lyrics.
#[derive(Clone, Copy)]
pub struct View {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub size: f32,
    pub alpha: f32,
    pub icons: bool,
    /// Soft dark halo that keeps words readable over a bright desktop.
    pub shadow: bool,
}

/// Words start appearing slightly early so they land on the beat.
const LEAD: f32 = 0.07;
const SPACE: f32 = 0.27;
const ICON_W: f32 = 1.3;
const ICON_SCALE: f32 = 0.88;

pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}
/// Overshoots a little before settling at 1.
fn ease_back(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.4 * x * x * x + 1.4 * x * x
}
fn bump(x: f32) -> f32 {
    (-x * x).exp()
}

pub fn draw(style: Style, p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    let t = t + LEAD;
    match style {
        Style::Butter => butter(p, song, t, v, pal),
        Style::Silk => silk(p, song, t, v, pal),
        Style::Fisheye => fisheye(p, song, t, v, pal),
        Style::Wall => wall(p, song, t, v, pal),
        Style::Constellation => constellation(p, song, t, v, pal),
        Style::Code => code(p, song, t, v, pal),
    }
}

/// Whether the letters of a word change shape next to each other or run right to left, as in
/// Arabic, Hebrew and Hindi. Such words are drawn whole, never letter by letter.
pub fn joined(s: &str) -> bool {
    // The second row: Tibetan, Burmese, Khmer, Mongolian and the smaller right-to-left scripts.
    s.chars().any(|c| matches!(c as u32, 0x0590..=0x0DFF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF
        | 0x0F00..=0x109F | 0x1780..=0x18AF | 0xA9E0..=0xA9FF | 0xAA60..=0xAA7F | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF))
}

/// How one glyph looks at a moment.
#[derive(Clone, Copy)]
struct Look {
    dx: f32,
    dy: f32,
    scale: f32,
    blur: f32,
    color: Rgb,
    alpha: f32,
}
impl Look {
    fn new(color: Rgb, alpha: f32) -> Look {
        Look { dx: 0.0, dy: 0.0, scale: 1.0, blur: 0.0, color, alpha }
    }
}

fn put(p: &mut Painter, v: &View, text: &str, icon: bool, x: f32, y: f32, size: f32, l: Look) {
    let a = l.alpha * v.alpha;
    let (x, y) = (x + l.dx * size, y + l.dy * size);
    if v.shadow {
        p.glyph(text, icon, x, y + size * 0.03, size, l.scale, 0.75, Rgb::BLACK, a * 0.75);
    }
    p.glyph(text, icon, x, y, size, l.scale, l.blur, l.color, a);
}

fn word_width(p: &mut Painter, w: &Word, icons: bool) -> f32 {
    p.run(&w.text).w + if icons && w.icon.is_some() { ICON_W } else { 0.0 }
}

/// Draws a word glyph by glyph with its line box starting at (x, y). The look callback gets the
/// glyph's position in the word (0..1) and whether it is the icon.
fn draw_word(
    p: &mut Painter,
    v: &View,
    w: &Word,
    mut x: f32,
    y: f32,
    size: f32,
    icons: bool,
    look: &dyn Fn(f32, bool) -> Look,
) {
    if icons && let Some(icon) = w.icon {
        put(p, v, icon, true, x, y, size * ICON_SCALE, look(0.0, true));
        x += ICON_W * size;
    }
    let run = p.run(&w.text);
    let n = run.glyphs.len().max(1) as f32;
    for (i, g) in run.glyphs.iter().enumerate() {
        put(p, v, &g.text, false, x + g.x * size, y, size, look(i as f32 / n, false));
    }
}

/// Where each word starts, in units of font size and in reading direction, and the full width.
fn row(p: &mut Painter, words: &[Word], rtl: bool, icons: bool) -> (Vec<f32>, f32) {
    let mut at = vec![0.0; words.len()];
    let (mut x, mut last) = (0.0, None::<usize>);
    for i in visual_order(words, rtl) {
        if let Some(j) = last {
            x += if i.abs_diff(j) == 1 && words[i.max(j)].glued { 0.0 } else { SPACE };
        }
        at[i] = x;
        x += word_width(p, &words[i], icons);
        last = Some(i);
    }
    (at, x)
}

/// Shrinks the font so a phrase never runs off the view.
fn fit(p: &mut Painter, words: &[Word], v: &View, icons: bool) -> (f32, f32) {
    let w = row(p, words, false, icons).1;
    let size = v.size.min(v.w * 0.92 / w.max(0.1));
    (size, w * size)
}

/// Index of the last item that has started, if any.
fn current<T>(items: &[T], t: f32, start: impl Fn(&T) -> f32) -> Option<usize> {
    items.partition_point(|i| start(i) <= t).checked_sub(1)
}

/// How long letters take to appear within a word: quick, but never slower than it is sung.
fn stagger(w: &Word) -> f32 {
    ((w.end - w.start) * 0.75).min(0.06 * w.text.chars().count() as f32).min(0.5)
}

// ---- Butter: the style from the video. Short phrases, each letter melting into place. ----

fn butter(p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    let Some(i) = current(&song.phrases, t, |l| l.start) else { return };
    for k in i.saturating_sub(1)..=i {
        butter_phrase(p, &song.phrases, k, t, &v, pal);
    }
}

/// When a phrase moves up from the lower row, by which time the one above it is gone.
fn rise(l: &Line) -> f32 {
    l.start + ((l.end - l.start) * 0.6).clamp(0.35, 1.3)
}

fn butter_phrase(p: &mut Painter, all: &[Line], k: usize, t: f32, v: &View, pal: Palette) {
    let l = &all[k];
    let below = k > 0 && l.start - all[k - 1].end < 1.4;
    let up = smooth((t - rise(l)) / 0.45);
    let lower = if below { 1.0 - up } else { 0.0 };
    // Leaving: dim as the next phrase starts, dissolve before it rises.
    let (mut fade, mut melt) = (1.0, 0.0);
    match all.get(k + 1) {
        Some(n) if n.start - l.end < 1.4 => {
            let u = (t - n.start) / (rise(n) - n.start);
            fade = 1.0 - 0.3 * smooth(u * 3.0) - 0.7 * smooth((u - 0.35) / 0.65);
            melt = smooth((u - 0.4) / 0.6) * 0.5;
        }
        _ => {
            let u = (t - l.end - 0.9) / 0.6;
            fade -= smooth(u);
            melt += smooth(u) * 0.5;
        }
    }
    if fade <= 0.0 {
        return;
    }
    let (size, width) = fit(p, &l.words, v, v.icons);
    let size = size * (1.0 - 0.06 * up);
    let width = width * (1.0 - 0.06 * up);
    let left = v.cx - width / 2.0;
    let y = v.cy - size * LINE_H / 2.0 + lower * v.size * 1.16;
    let at = row(p, &l.words, l.rtl, v.icons).0;
    for (w, at) in l.words.iter().zip(at) {
        if w.start > t {
            break;
        }
        let spread = stagger(w);
        let look = |at: f32, icon: bool| {
            let age = t - w.start - at * spread;
            let k = ease_out(age / 0.42);
            let flash = smooth(age / 0.12) * (1.0 - smooth((age - 0.15) / 0.5));
            let color = if icon {
                pal.accent.mix(pal.lyric.mix(Rgb::WHITE, 0.3), flash * 0.7)
            } else {
                // A darker band sweeps through each word once it has settled.
                let band = bump((age - 0.75) / 0.13) * 0.6;
                pal.lyric.mix(Rgb::WHITE, flash * 0.3).mix(pal.accent, band)
            };
            Look {
                dx: 0.0,
                dy: (1.0 - k) * 0.24,
                scale: 1.0 + (1.0 - k) * 0.16,
                blur: (1.0 - k).powf(0.8) + melt,
                color,
                alpha: smooth(age / 0.2) * fade,
            }
        };
        draw_word(p, v, w, left + at * size, y, size, v.icons, &look);
    }
}

// ---- Silk: a phrase at a time, words sharpening into focus where they stand. ----

fn silk(p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    let Some(i) = current(&song.phrases, t, |l| l.start - 0.15) else { return };
    for k in i.saturating_sub(1)..=i {
        let l = &song.phrases[k];
        let out = song.phrases.get(k + 1).map_or(l.end + 1.5, |n| (n.start - 0.15).min(l.end + 1.5));
        let gone = smooth((t - out) / 0.35);
        let (size, width) = fit(p, &l.words, &v, false);
        let left = v.cx - width / 2.0;
        let y = v.cy - size * LINE_H / 2.0;
        let at = row(p, &l.words, l.rtl, false).0;
        for (w, at) in l.words.iter().zip(at) {
            let dur = (w.end - w.start).clamp(0.25, 0.7);
            let look = |at: f32, _| {
                let k = smooth((t - w.start + 0.12 - at * 0.08) / dur);
                // Unsung words are already there as a faint haze.
                let haze = smooth((t - l.start + 0.15) / 0.3) * 0.22;
                Look {
                    blur: (1.0 - k) + gone,
                    alpha: (haze + (1.0 - haze) * k) * (1.0 - gone),
                    ..Look::new(pal.accent.mix(pal.lyric, k), 1.0)
                }
            };
            draw_word(p, &v, w, left + at * size, y, size, false, &look);
        }
    }
}

// ---- Fisheye: a column of words rolling past a lens. ----

fn fisheye(p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    let words = &song.words;
    let Some(i) = current(words, t, |w| w.start) else { return };
    let roll = i as f32 - 1.0 + ease_out((t - words[i].start) / 0.32);
    let quiet = smooth((t - words[i].end - 1.5) / 0.5);
    let from = (roll.floor() as isize - 2).max(0) as usize;
    for (n, w) in words.iter().enumerate().skip(from).take(6) {
        let d = n as f32 - roll;
        // Words far in the future would spoil the pause before them.
        let soon = 1.0 - smooth((w.start - t - 1.2) / 0.6);
        let lens = bump(d * 0.95);
        let (size, width) =
            fit(p, std::slice::from_ref(w), &View { size: v.size * (0.42 + 1.15 * lens), ..v }, false);
        let y = v.cy + v.size * 1.75 * (d * 0.85).atan() - size * LINE_H / 2.0;
        let look = |_: f32, _| Look {
            blur: (d.abs() - 0.6).max(0.0) * 0.3,
            alpha: (1.0 - d.abs() * 0.4).clamp(0.0, 1.0) * (1.0 - quiet) * soon,
            ..Look::new(pal.accent.mix(pal.lyric, lens), 1.0)
        };
        draw_word(p, &v, w, v.cx - width / 2.0, y, size, false, &look);
    }
}

// ---- Wall: the whole song rising past, the sung line lit word by word. ----

fn wall(p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    let i = current(&song.lines, t, |l| l.start - 0.2).unwrap_or(0);
    let base = v.size * 0.72;
    let left = v.cx - v.w * 0.36;
    let max_w = v.w * 0.72;
    // Long lines wrap, so rows are laid out around the current line.
    let mut rows_of = |l: &Line| {
        let mut spans = vec![];
        let (mut x, mut from) = (0.0, 0);
        for (n, w) in l.words.iter().enumerate() {
            let ww = p.run(&w.text).w * base;
            let gap = if w.glued || n == from { 0.0 } else { SPACE * base };
            if x + gap + ww > max_w && n > from {
                spans.push(from..n);
                (x, from) = (ww, n);
            } else {
                x += gap + ww;
            }
        }
        spans.push(from..l.words.len());
        let place = |s: std::ops::Range<usize>| {
            let (at, w) = row(p, &l.words[s.clone()], l.rtl, false);
            // Right-to-left lines start from the right edge.
            let edge = if l.rtl { max_w - w * base } else { 0.0 };
            s.zip(at).map(|(n, x)| (n, edge + x * base)).collect::<Vec<_>>()
        };
        spans.into_iter().map(place).collect::<Vec<_>>()
    };
    let row_h = base * 1.22;
    let gap = base * 0.5;
    let near = i.saturating_sub(4)..(i + 5).min(song.lines.len());
    let laid: Vec<_> = near.clone().map(|k| (k, rows_of(&song.lines[k]))).collect();
    let height = |k: usize| laid.iter().find(|r| r.0 == k).map_or(0.0, |r| r.1.len() as f32 * row_h + gap);
    let above: f32 = near.clone().take_while(|&k| k < i).map(height).sum();
    let settle = ease_out((t - song.lines[i].start + 0.2) / 0.55);
    let mut y = v.cy - row_h / 2.0 - above + if i > 0 { height(i - 1) * (1.0 - settle) } else { 0.0 };
    for (k, rows) in &laid {
        let l = &song.lines[*k];
        let h = rows.len() as f32 * row_h;
        let far = ((y + h / 2.0 - v.cy).abs() / (v.h * 0.5)).min(1.0);
        let lit = if *k == i { settle } else if *k + 1 == i { 1.0 - settle } else { 0.0 };
        let edge = 1.0 - smooth((far - 0.45) / 0.55);
        for row in rows {
            for &(n, x) in row {
                let w = &l.words[n];
                let look = |at: f32, _| {
                    let sung = smooth((t - w.start - at * (w.end - w.start).min(1.2)) / 0.18) * lit;
                    Look {
                        dy: -0.04 * sung,
                        blur: far * 0.35 * (1.0 - lit),
                        alpha: (0.30 + 0.25 * lit + 0.45 * sung) * edge,
                        ..Look::new(pal.accent.mix(pal.lyric, 0.35 + 0.65 * sung), 1.0)
                    }
                };
                draw_word(p, &v, w, left + x, y, base, false, &look);
            }
            y += row_h;
        }
        y += gap;
    }
}

// ---- Constellation: each line is traced through stars, one per word. ----

fn noise(n: usize) -> f32 {
    let x = (n as u32).wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    let x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    ((x ^ (x >> 13)) & 0xffff) as f32 / 65535.0
}

fn constellation(p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    let Some(i) = current(&song.lines, t, |l| l.start) else { return };
    let size = v.size * 0.5;
    // A few background stars, twinkling out of step.
    for n in 0..36 {
        let (x, y) = (noise(n * 3 + 1) - 0.5, noise(n * 3 + 2) - 0.5);
        let a = 0.10 + 0.14 * (t * (0.5 + noise(n)) + n as f32).sin().abs();
        p.circle(v.cx + x * v.w * 0.9, v.cy + y * v.size * 7.0, v.size * 0.018 * (0.6 + noise(n + 99)), pal.lyric, a * v.alpha);
    }
    for k in i.saturating_sub(1)..=i {
        let l = &song.lines[k];
        let out = song.lines.get(k + 1).map_or(l.end + 1.5, |n| n.start.min(l.end + 1.5));
        let gone = smooth((t - out) / 0.4);
        if gone >= 1.0 {
            continue;
        }
        let fade = (1.0 - gone) * v.alpha;
        // Two staggered rows once a line gets long, tracing down and back.
        let per = if l.words.len() > 6 { l.words.len().div_ceil(2) } else { l.words.len() };
        let rows = l.words.len().div_ceil(per);
        let step = (v.w * 0.84 / per as f32).min(v.size * 3.4);
        let stars: Vec<(f32, f32)> = (0..l.words.len())
            .map(|n| {
                let (r, c) = (n / per, n % per);
                let c = if (r == 1) != l.rtl { per - 1 - c } else { c } as f32;
                let seed = k * 31 + n;
                let zig = if n % 2 == 0 { -0.32 } else { 0.32 };
                (
                    v.cx + (c - (per as f32 - 1.0) / 2.0) * step + (noise(seed) - 0.5) * step * 0.2,
                    v.cy + (r as f32 - (rows as f32 - 1.0) / 2.0) * v.size * 2.3
                        + (zig + (noise(seed + 7) - 0.5) * 0.4) * v.size,
                )
            })
            .collect();
        for (n, w) in l.words.iter().enumerate() {
            let (x, y) = stars[n];
            let age = t - w.start;
            // The line reaches out during the previous word and lands as this one is sung.
            if n > 0 {
                let from = l.words[n - 1].start;
                let u = smooth((t - from) / (w.start - from).max(0.1));
                let (px, py) = stars[n - 1];
                let tip = (px + (x - px) * u, py + (y - py) * u);
                if u > 0.0 {
                    p.line((px, py), tip, v.size * 0.022, pal.accent, 0.9 * fade);
                }
            }
            if age < 0.0 {
                continue;
            }
            let pop = 1.0 - smooth(age / 0.7);
            p.circle(x, y, v.size * (0.10 + 0.22 * ease_out(age / 0.4)), pal.accent, 0.35 * pop * fade);
            p.circle(x, y, v.size * 0.075 * ease_back(age / 0.3), pal.lyric.mix(Rgb::WHITE, pop), fade);
            let width = word_width(p, w, false);
            let size = size.min(step * 1.25 / width);
            let look = |at: f32, _| {
                let k = ease_out((age - at * stagger(w)) / 0.4);
                Look {
                    dy: (1.0 - k) * 0.2,
                    blur: 1.0 - k + gone,
                    alpha: k * (1.0 - gone),
                    ..Look::new(pal.lyric.mix(Rgb::WHITE, pop * 0.3), 1.0)
                }
            };
            draw_word(p, &v, w, x - width * size / 2.0, y + v.size * 0.14, size, false, &look);
        }
    }
}

// ---- Code: the song typed into an editor. ----

fn code(p: &mut Painter, song: &Song, t: f32, v: View, pal: Palette) {
    const FONT: &str = "Consolas";
    let Some(i) = current(&song.lines, t, |l| l.start) else { return };
    let size = v.size * 0.42;
    let row = size * 1.6;
    let cell = p.text_width("0", FONT, size, 400);
    let cols = 44.0f32.min(v.w * 0.9 / cell);
    let left = v.cx - cols * cell / 2.0;
    let dim = pal.accent.mix(pal.lyric, 0.25);
    let settle = ease_out((t - song.lines[i].start) / 0.25);
    const KEEP: usize = 5;
    for k in i.saturating_sub(KEEP)..=i {
        let l = &song.lines[k];
        let back = (i - k) as f32 + if i > 0 { settle - 1.0 } else { 0.0 };
        let y = v.cy + row * 1.5 - back * row;
        let a = v.alpha * (1.0 - (back / KEEP as f32).max(0.0)) * if k == i { 1.0 } else { 0.7 };
        let mut typed = String::new();
        for w in &l.words {
            let n = w.text.chars().count() as f32;
            let shown = ((t - w.start) / stagger(w).max(0.05) * n).clamp(0.0, n) as usize;
            if t < w.start {
                break;
            }
            if !typed.is_empty() && !w.glued {
                typed.push(' ');
            }
            typed.extend(w.text.chars().take(shown));
        }
        let done = t > l.end;
        let call = ["sing", "echo", "print", "play"][k % 4];
        let number = format!("{:>3}  ", k + 1);
        let close = if done { "\");" } else { "" };
        let mut x = left;
        // Overlong lines are typed smaller instead of running off. They start at `left`, so the room
        // for them ends at the right edge, with everything around the words and the caret inside.
        let mut whole = String::new();
        for w in &l.words {
            whole.extend((!whole.is_empty() && !w.glued).then_some(' '));
            whole.push_str(&w.text);
        }
        // Marks that make the text a right-to-left passage, whatever its words are.
        let mark = |s: String| if l.rtl { format!("\u{202B}{s}\u{202C}") } else { s };
        let (typed, whole) = (mark(typed), mark(whole));
        let sung = p.text_width(&whole, FONT, size, 400);
        let rest = p.text_width(&format!("{number}{call}(\"\");"), FONT, size, 400) + cell;
        let s = size * ((v.cx + v.w * 0.47 - left) / (sung + rest)).min(1.0);
        let mut caret = None;
        for (text, c, al) in [
            (number.as_str(), dim, 0.45),
            (call, pal.glow_b.mix(pal.accent, 0.4), 1.0),
            ("(\"", dim, 0.9),
            (typed.as_str(), pal.lyric, 1.0),
            (close, dim, 0.9),
        ] {
            let width = p.text_width(text, FONT, s, 400);
            let mut next = x + width;
            // Right-to-left words are typed from the right edge of the room the line needs.
            if l.rtl && text == typed {
                next = x + sung * s / size;
                x = next - width;
                caret = Some(x - s * 0.56);
            }
            if v.shadow {
                p.text(text, FONT, x + 1.5, y + 1.5, s, 400, Align::Left, Rgb::BLACK, a * 0.8);
            }
            p.text(text, FONT, x, y, s, 400, Align::Left, c, a * al);
            x = next;
        }
        let x = if done { x } else { caret.unwrap_or(x) };
        if k == i && (!done || (t * 1.8) as i32 % 2 == 0) {
            p.fill(crate::painter::rect(x + s * 0.06, y + s * 0.1, s * 0.5, s * 1.08), 0.0, pal.lyric, a * 0.85);
        }
    }
}
