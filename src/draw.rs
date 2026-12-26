//! Software canvas, NT-style bevels and text. Shared origin with rcontrol (oldraspi-cpanel).

use crate::doc::Bitmap;
use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont};
use ruztpi_bidi::{is_mark, layout, Base};
use std::collections::HashMap;

pub const FACE: u32 = 0xced7c5;
pub const LIGHT: u32 = 0xffffff;
pub const SHADOW: u32 = 0x73866b;
pub const DARK: u32 = 0x000000;
pub const HILITE: u32 = 0x296931;

/// Font size in pixels per em.
const EM: f32 = 12.0;
/// Rasterized glyphs kept before the cache is emptied.
const MAX_GLYPHS: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        Canvas { w, h, px: vec![FACE; (w * h) as usize] }
    }

    pub fn set(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    pub fn fill(&mut self, r: Rect, c: u32) {
        let (x0, x1) = (r.x.clamp(0, self.w), (r.x + r.w).clamp(0, self.w));
        for y in r.y.max(0)..(r.y + r.h).min(self.h) {
            let row = (y * self.w) as usize;
            if x0 < x1 {
                self.px[row + x0 as usize..row + x1 as usize].fill(c);
            }
        }
    }

    fn edge(&mut self, r: Rect, top_left: u32, bottom_right: u32) {
        self.fill(Rect::new(r.x, r.y, r.w - 1, 1), top_left);
        self.fill(Rect::new(r.x, r.y, 1, r.h - 1), top_left);
        self.fill(Rect::new(r.x, r.y + r.h - 1, r.w, 1), bottom_right);
        self.fill(Rect::new(r.x + r.w - 1, r.y, 1, r.h), bottom_right);
    }

    fn inner(r: Rect) -> Rect {
        Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2)
    }

    /// Raised button border.
    pub fn raised(&mut self, r: Rect) {
        self.edge(r, LIGHT, DARK);
        self.edge(Self::inner(r), FACE, SHADOW);
    }

    /// Pressed button border.
    pub fn pressed(&mut self, r: Rect) {
        self.edge(r, DARK, LIGHT);
        self.edge(Self::inner(r), SHADOW, FACE);
    }

    /// Draw ASCII art: every character is looked up in `pal`, others are transparent.
    pub fn art(&mut self, x: i32, y: i32, rows: &[&str], pal: impl Fn(u8) -> Option<u32>) {
        for (j, row) in rows.iter().enumerate() {
            for (i, b) in row.bytes().enumerate() {
                if let Some(c) = pal(b) {
                    self.set(x + i as i32, y + j as i32, c);
                }
            }
        }
    }

    /// Thin sunken border of status bars and sliders.
    pub fn sunken(&mut self, r: Rect) {
        self.edge(r, SHADOW, LIGHT);
    }

    /// Sunken border of text fields and lists.
    pub fn field(&mut self, r: Rect, inside: u32) {
        self.fill(r, inside);
        self.edge(r, SHADOW, LIGHT);
        self.edge(Self::inner(r), DARK, FACE);
    }

    /// Etched horizontal line of menus.
    pub fn rule(&mut self, x: i32, y: i32, w: i32) {
        self.fill(Rect::new(x, y, w, 1), SHADOW);
        self.fill(Rect::new(x, y + 1, w, 1), LIGHT);
    }

    /// Smallest rectangle that differs from `old`, or everything if the sizes differ.
    pub fn changed(&self, old: &Canvas) -> Option<Rect> {
        if (self.w, self.h) != (old.w, old.h) {
            return Some(Rect::new(0, 0, self.w, self.h));
        }
        let w = self.w as usize;
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, 0, 0);
        for (y, (a, b)) in self.px.chunks_exact(w).zip(old.px.chunks_exact(w)).enumerate() {
            if a == b {
                continue;
            }
            let differs = |i: &usize| a[*i] != b[*i];
            x0 = x0.min((0..w).find(differs).unwrap_or(w));
            x1 = x1.max((0..w).rev().find(differs).map_or(0, |i| i + 1));
            if y1 == 0 {
                y0 = y;
            }
            y1 = y + 1;
        }
        (y1 > 0).then(|| Rect::new(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32))
    }

    fn blend(&mut self, x: i32, y: i32, c: u32, a: u8) {
        if a == 0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let d = &mut self.px[(y * self.w + x) as usize];
        let a = a as u32;
        let mix = |s: u32| {
            let (f, b) = (c >> s & 255, *d >> s & 255);
            ((f * a + b * (255 - a) + 127) / 255) << s
        };
        *d = mix(16) | mix(8) | mix(0);
    }
}

/// A push button with its caption.
pub fn button(c: &mut Canvas, f: &mut Fonts, r: Rect, text: &str, down: bool) {
    c.fill(r, FACE);
    if down { c.pressed(r) } else { c.raised(r) }
    let push = i32::from(down);
    let x = r.x + (r.w - f.width(text)) / 2 + push;
    f.text(c, x, r.y + (r.h - 14) / 2 + push, text, DARK);
}

struct Glyphs {
    left: i32,
    top: i32,
    w: i32,
    adv: i32,
    data: Vec<u8>,
}

/// DejaVu Sans, mapped from disk so its pages can be dropped by the kernel. Pictures must
/// remain viewable without the font, so a missing one only leaves the texts out.
pub struct Fonts {
    face: Option<(FontRef<'static>, PxScale)>,
    cache: HashMap<char, Glyphs>,
}

/// Scale that makes the font `size` pixels per em.
fn px_scale(face: &FontRef<'static>, size: i32) -> PxScale {
    PxScale::from(size as f32 * face.height_unscaled() / face.units_per_em().unwrap_or(2048.0))
}

pub const LINE_H: i32 = 14;
/// Distance from the top of a text line to its baseline.
const ASCENT: i32 = 11;

impl Fonts {
    pub fn load() -> Self {
        const DIRS: [&str; 3] =
            ["/usr/share/fonts/dejavu", "/usr/share/fonts/truetype/dejavu", "/usr/share/fonts/TTF"];
        let face = DIRS.iter().find_map(|d| Self::map(&format!("{d}/DejaVuSans.ttf"))).map(|f| {
            let scale = EM * f.height_unscaled() / f.units_per_em().unwrap_or(2048.0);
            (f, PxScale::from(scale))
        });
        if face.is_none() {
            eprintln!("rpaint: DejaVu Sans not found (Alpine: apk add font-dejavu)");
        }
        Fonts { face, cache: HashMap::new() }
    }

    fn map(path: &str) -> Option<FontRef<'static>> {
        let file = std::fs::File::open(path).ok()?;
        // SAFETY: system font files are replaced, not rewritten in place, by the package manager.
        let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        // The font lives as long as the process.
        FontRef::try_from_slice(Box::leak(Box::new(map))).ok()
    }

    fn glyph(&mut self, ch: char) -> &Glyphs {
        if self.cache.len() >= MAX_GLYPHS && !self.cache.contains_key(&ch) {
            self.cache.clear();
        }
        let face = &self.face;
        self.cache.entry(ch).or_insert_with(|| {
            let Some((face, scale)) = face else {
                return Glyphs { left: 0, top: 0, w: 0, adv: 7, data: Vec::new() };
            };
            let scale = *scale;
            let id = face.glyph_id(ch);
            let adv = face.as_scaled(scale).h_advance(id).round() as i32;
            let glyph: Glyph = id.with_scale(scale);
            let mut bmp = Glyphs { left: 0, top: 0, w: 0, adv, data: Vec::new() };
            if let Some(o) = face.outline_glyph(glyph) {
                let b = o.px_bounds();
                bmp.left = b.min.x as i32;
                bmp.top = b.min.y as i32;
                bmp.w = b.width() as i32;
                bmp.data = vec![0; bmp.w as usize * b.height() as usize];
                o.draw(|x, y, v| {
                    let i = y as usize * bmp.w as usize + x as usize;
                    if let Some(d) = bmp.data.get_mut(i) {
                        *d = (v.clamp(0.0, 1.0) * 255.0) as u8;
                    }
                });
            }
            bmp
        })
    }

    pub fn width(&mut self, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(c).adv).sum()
    }

    /// Shorten `s` with an ellipsis so that it fits in `max` pixels.
    pub fn fit(&mut self, s: &str, max: i32) -> String {
        if self.width(s) <= max {
            return s.to_string();
        }
        // In a very narrow space a few letters say more than an ellipsis.
        let dots = if max < 48 { "" } else { "..." };
        let mut left = max - self.width(dots);
        let mut out = String::new();
        for c in s.chars() {
            left -= self.glyph(c).adv;
            if left < 0 {
                break;
            }
            out.push(c);
        }
        out.push_str(dots);
        out
    }

    /// Draw one line whose top-left corner is at (x, y).
    pub fn text(&mut self, c: &mut Canvas, x: i32, y: i32, s: &str, color: u32) {
        let base = y + ASCENT;
        let mut pen = x;
        for ch in s.chars() {
            let g = self.glyph(ch);
            for (i, &a) in g.data.iter().enumerate() {
                let i = i as i32;
                c.blend(pen + g.left + i % g.w, base + g.top + i / g.w, color, a);
            }
            pen += g.adv;
        }
    }

    /// Width of one line of picture text `size` pixels high.
    pub fn stamp_width(&self, s: &str, size: i32) -> i32 {
        let Some((face, _)) = &self.face else { return 0 };
        let font = face.as_scaled(px_scale(face, size));
        layout(s, Base::Auto)
            .iter()
            .filter(|c| !is_mark(c.ch))
            .map(|c| font.h_advance(face.glyph_id(c.ch)))
            .sum::<f32>()
            .ceil() as i32
    }

    /// Where text placed at `x` begins: a line in a right-to-left script ends there instead.
    pub fn stamp_left(&self, s: &str, size: i32, x: i32) -> i32 {
        if right_to_left(s) {
            x - self.stamp_width(s, size)
        } else {
            x
        }
    }

    /// Writes text into the picture without smoothing, so that pixels stay pure colours.
    pub fn stamp(&self, image: &mut Bitmap, x: i32, y: i32, s: &str, size: i32, color: u32) {
        let Some((face, _)) = &self.face else { return };
        let scale = px_scale(face, size);
        let font = face.as_scaled(scale);
        let base = font.ascent().round();
        let mut pen = 0.0;
        let mut previous = 0.0;
        // Arabic is joined and put in reading order first.
        for cell in layout(s, Base::Auto) {
            let id = face.glyph_id(cell.ch);
            let advance = if is_mark(cell.ch) { 0.0 } else { font.h_advance(id) };
            if let Some(o) = face.outline_glyph(id.with_scale(scale)) {
                let b = o.px_bounds();
                // A vowel sign is centred over the letter before it.
                let at = if is_mark(cell.ch) { pen - previous / 2.0 - (b.min.x + b.max.x) / 2.0 } else { pen };
                let (left, top) = (x + (at + b.min.x) as i32, y + (base + b.min.y) as i32);
                o.draw(|i, j, v| {
                    if v >= 0.45 {
                        image.set(left + i as i32, top + j as i32, color);
                    }
                });
            }
            pen += advance;
            if advance > 0.0 {
                previous = advance;
            }
        }
    }

    /// Break text into lines at spaces, and inside words wider than a line, such as file names.
    pub fn wrap(&mut self, text: &str, max: i32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                if !line.is_empty() && self.width(&line) + self.width(" ") + self.width(word) > max {
                    lines.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                for c in word.chars() {
                    if !line.is_empty() && self.width(&line) + self.glyph(c).adv > max {
                        lines.push(std::mem::take(&mut line));
                    }
                    line.push(c);
                }
            }
            lines.push(line);
        }
        lines
    }
}

/// Whether the first letter of the line is from a right-to-left script.
fn right_to_left(s: &str) -> bool {
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_outside_the_canvas_is_clipped() {
        let mut c = Canvas::new(4, 4);
        c.fill(Rect::new(-5, -5, 100, 100), 1);
        assert!(c.px.iter().all(|&p| p == 1));
        c.fill(Rect::new(10, 10, 5, 5), 2);
        c.raised(Rect::new(-2, -2, 9, 9));
    }

    #[test]
    fn finds_the_changed_rectangle() {
        let old = Canvas::new(10, 8);
        let mut new = old.clone();
        assert_eq!(new.changed(&old), None);
        new.set(3, 2, 1);
        new.set(7, 5, 1);
        assert_eq!(new.changed(&old), Some(Rect::new(3, 2, 5, 4)));
        assert_eq!(new.changed(&Canvas::new(1, 1)), Some(Rect::new(0, 0, 10, 8)));
    }

    #[test]
    fn wraps_at_spaces_and_inside_long_words() {
        // Without a font every character is 7 pixels wide.
        let mut f = Fonts { face: None, cache: HashMap::new() };
        assert_eq!(f.wrap("cannot open file", 77), ["cannot open", "file"]);
        assert_eq!(f.wrap("a\nabcdefgh", 21), ["a", "abc", "def", "gh"]);
        assert_eq!(f.wrap("ab", 0), ["a", "b"]);
    }

    #[test]
    fn blending_uses_alpha() {
        let mut c = Canvas::new(1, 1);
        c.px[0] = 0;
        c.blend(0, 0, 0xffffff, 0);
        assert_eq!(c.px[0], 0);
        c.blend(0, 0, 0xffffff, 255);
        assert_eq!(c.px[0], 0xffffff);
    }
}
