//! Records what to draw; PlayerView.java replays it on Android's canvas. It has the same calls as
//! the Windows painter, so the lyric styles are shared unchanged.
use crate::config::Rgb;
use std::collections::HashMap;
use std::rc::Rc;

/// Height of a line box relative to font size.
pub const LINE_H: f32 = 1.35;
const BLUR_STEPS: f32 = 10.0;
/// Texts remembered before starting over.
const MAX_TEXTS: usize = 3000;

#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

pub struct Glyph {
    pub text: String,
    /// Offset in units of font size.
    pub x: f32,
}
pub struct Run {
    pub glyphs: Vec<Glyph>,
    pub w: f32,
}

/// The faces PlayerView.java knows by number.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Lyric,
    Bold,
    Plain,
    Code,
}
impl Face {
    fn of(font: &str, weight: i32) -> Face {
        match font {
            "Consolas" => Face::Code,
            _ if weight >= 600 => Face::Bold,
            _ => Face::Plain,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Previous,
    Play,
    Pause,
    Next,
    Moon,
    YouTubeMusic,
    Spotify,
}

/// Which way a cover dissolves into the backdrop.
#[derive(Clone, Copy)]
pub enum Fade {
    No,
    Down,
    Right,
}

/// Measures a text at font size 1: the total width, then the UTF-16 length and offset of each character.
pub type Measure = Box<dyn Fn(&str, Face) -> Vec<f32>>;

pub struct Painter {
    pub out: Vec<i32>,
    pub texts: Vec<String>,
    /// Goes up when `texts` starts over, so the other side forgets its copies.
    pub era: i32,
    /// How many pieces of glass were asked for, for the tests.
    pub panes: usize,
    ids: HashMap<String, i32>,
    runs: HashMap<String, Rc<Run>>,
    widths: HashMap<(String, Face), f32>,
    measure: Measure,
}

pub fn argb(c: Rgb, a: f32) -> i32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (b(a) << 24 | b(c.0) << 16 | b(c.1) << 8 | b(c.2)) as i32
}

impl Painter {
    pub fn new(measure: Measure) -> Painter {
        Painter { out: vec![], texts: vec![], era: 0, panes: 0, ids: HashMap::new(), runs: HashMap::new(), widths: HashMap::new(), measure }
    }

    pub fn begin(&mut self) {
        self.out.clear();
        if self.texts.len() > MAX_TEXTS {
            self.era += 1;
            self.texts.clear();
            self.ids.clear();
            self.runs.clear();
            self.widths.clear();
        }
    }

    fn op(&mut self, code: i32, v: &[f32]) {
        self.out.push(code);
        self.out.extend(v.iter().map(|f| f.to_bits() as i32));
    }

    fn id(&mut self, s: &str) -> i32 {
        if let Some(&i) = self.ids.get(s) {
            return i;
        }
        let i = self.texts.len() as i32;
        self.texts.push(s.to_string());
        self.ids.insert(s.to_string(), i);
        i
    }

    pub fn run(&mut self, text: &str) -> Rc<Run> {
        if let Some(r) = self.runs.get(text) {
            return r.clone();
        }
        let m = (self.measure)(text, Face::Lyric);
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut at = 0;
        let glyphs = m.get(1..).unwrap_or(&[]).chunks_exact(2).map(|c| {
            let end = (at + c[0] as usize).min(units.len());
            let text = String::from_utf16_lossy(&units[at..end]);
            at = end;
            Glyph { text, x: c[1] }
        });
        let glyphs = if crate::styles::joined(text) { vec![Glyph { text: text.to_string(), x: 0.0 }] } else { glyphs.collect() };
        let r = Rc::new(Run { glyphs, w: m.first().copied().unwrap_or(0.0) });
        self.runs.insert(text.to_string(), r.clone());
        r
    }

    /// Draws one glyph. (x, y) is the top-left of its line box before scaling; `scale` is about the
    /// glyph centre; `blur` runs 0..1.
    #[allow(clippy::too_many_arguments)]
    pub fn glyph(&mut self, text: &str, icon: bool, x: f32, y: f32, size: f32, scale: f32, blur: f32, c: Rgb, a: f32) {
        if a < 0.004 || text.trim().is_empty() || size < 2.0 {
            return;
        }
        // Drawn near the final size, on a coarse grid so animated sizes reuse pictures.
        let px = ((size * scale / 4.0).round() * 4.0).clamp(4.0, 400.0);
        let level = (blur.clamp(0.0, 1.0) * BLUR_STEPS).round();
        let w = if icon { 1.4 } else { self.run(text).w };
        let (x, y) = (x + w * size * (1.0 - scale) / 2.0, y + size * LINE_H * (1.0 - scale) / 2.0);
        let id = self.id(text);
        self.out.extend([1, id, icon as i32, px as i32, level as i32, argb(c, a)]);
        self.out.extend([x, y, size * scale / px].map(|f| f.to_bits() as i32));
    }

    pub fn fill(&mut self, r: Rect, radius: f32, c: Rgb, a: f32) {
        self.op(2, &[r.x, r.y, r.w, r.h, radius]);
        self.out.push(argb(c, a));
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        self.fill(rect(x - r, y - r, 2.0 * r, 2.0 * r), r, c, a);
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, alpha: f32) {
        self.op(3, &[a.0, a.1, b.0, b.1, width]);
        self.out.push(argb(c, alpha));
    }

    pub fn text_width(&mut self, text: &str, font: &str, size: f32, weight: i32) -> f32 {
        let key = (text.to_string(), Face::of(font, weight));
        if let Some(w) = self.widths.get(&key) {
            return w * size;
        }
        let w = (self.measure)(text, key.1).first().copied().unwrap_or(0.0);
        self.widths.insert(key, w);
        w * size
    }

    /// Unanimated text. `x` is the left, centre or right according to `align`; `y` the top.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, s: &str, font: &str, x: f32, y: f32, size: f32, weight: i32, align: Align, c: Rgb, a: f32) {
        let w = if align == Align::Left { 0.0 } else { self.text_width(s, font, size, weight) };
        let x = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        let id = self.id(s);
        self.out.extend([4, id, Face::of(font, weight) as i32, argb(c, a)]);
        self.out.extend([x, y, size].map(|f| f.to_bits() as i32));
    }

    /// Fills `r` with a cover, cropped to fit.
    pub fn cover(&mut self, id: i32, soft: bool, r: Rect, fade: Fade, a: f32) {
        self.out.extend([5, id * 2 + soft as i32, fade as i32]);
        self.out.extend([r.x, r.y, r.w, r.h, a].map(|f| f.to_bits() as i32));
    }

    /// A small square picture with round corners.
    pub fn picture(&mut self, id: i32, r: Rect, radius: f32, a: f32) {
        self.out.extend([10, id * 2]);
        self.out.extend([r.x, r.y, r.w, r.h, radius, a].map(|f| f.to_bits() as i32));
    }

    pub fn ring(&mut self, x: f32, y: f32, r: f32, width: f32, c: Rgb, a: f32) {
        self.op(11, &[x, y, r, width]);
        self.out.push(argb(c, a));
    }

    /// Top to bottom.
    pub fn gradient(&mut self, r: Rect, from: (Rgb, f32), to: (Rgb, f32)) {
        self.op(6, &[r.x, r.y, r.w, r.h]);
        self.out.extend([argb(from.0, from.1), argb(to.0, to.1)]);
    }

    /// `r` is half the icon's height.
    pub fn icon(&mut self, i: Icon, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        self.out.extend([7, i as i32, argb(c, a)]);
        self.out.extend([x, y, r].map(|f| f.to_bits() as i32));
    }

    /// Light along one edge of the screen (0 top, 1 right, 2 bottom, 3 left), brightest at the edge.
    /// `core` is the part of the depth that is fully bright; colours run from the left or the top.
    pub fn glow(&mut self, edge: i32, r: Rect, core: f32, colours: &[(Rgb, f32)]) {
        self.out.extend([12, edge]);
        self.out.extend([r.x, r.y, r.w, r.h, core].map(|f| f.to_bits() as i32));
        self.out.push(colours.len() as i32);
        self.out.extend(colours.iter().map(|(c, a)| argb(*c, *a)));
    }

    /// Takes what is drawn so far as the view through the glass that follows. Not inside a clip.
    pub fn behind_glass(&mut self) {
        self.panes += 1;
        self.out.push(14);
    }
    /// A pane of glass, coloured by `tint` as strongly as `strength`.
    pub fn glass(&mut self, r: Rect, radius: f32, tint: Rgb, strength: f32, a: f32) {
        self.panes += 1;
        self.op(13, &[r.x, r.y, r.w, r.h, radius]);
        self.out.extend([argb(tint, strength), a.to_bits() as i32]);
    }

    /// The light on a small clear drop. Whatever shows through it is drawn before.
    pub fn bead(&mut self, r: Rect, a: f32) {
        self.panes += 1;
        self.op(15, &[r.x, r.y, r.w, r.h, r.h / 2.0, a]);
    }

    /// A circle of `spread` around a touch, seen only inside the rounded shape `r`.
    #[allow(clippy::too_many_arguments)]
    pub fn ripple(&mut self, r: Rect, radius: f32, x: f32, y: f32, spread: f32, c: Rgb, a: f32) {
        self.op(16, &[r.x, r.y, r.w, r.h, radius, x, y, spread]);
        self.out.push(argb(c, a));
    }

    /// A round shape with soft corners: how many, and how deep the dents between them are. Two sets
    /// add up, so that one shape can turn into another.
    pub fn blob(&mut self, at: (f32, f32), r: f32, one: (f32, f32), two: (f32, f32), angle: f32, c: Rgb, a: f32) {
        self.op(17, &[at.0, at.1, r, one.0, one.1, two.0, two.1, angle]);
        self.out.push(argb(c, a));
    }

    /// A line in waves `high` to each side and `long` from top to top; `phase` counts whole waves.
    #[allow(clippy::too_many_arguments)]
    pub fn wave(&mut self, x0: f32, x1: f32, y: f32, high: f32, long: f32, phase: f32, width: f32, c: Rgb, a: f32) {
        self.op(18, &[x0, x1, y, high, long, phase.fract(), width]);
        self.out.push(argb(c, a));
    }

    /// A small picture given pixel by pixel, row by row, stretched over a box with round corners.
    pub fn pixels(&mut self, r: Rect, radius: f32, across: usize, colours: &[Rgb]) {
        self.op(20, &[r.x, r.y, r.w, r.h, radius]);
        self.out.extend([across as i32, (colours.len() / across) as i32]);
        self.out.extend(colours.iter().map(|c| argb(*c, 1.0)));
    }

    /// Like `clip`, with round corners.
    pub fn clip_round(&mut self, r: Rect, radius: f32) {
        self.op(19, &[r.x, r.y, r.w, r.h, radius]);
    }
    pub fn clip(&mut self, r: Rect) {
        self.op(8, &[r.x, r.y, r.w, r.h]);
    }
    pub fn unclip(&mut self) {
        self.out.push(9);
    }
}
