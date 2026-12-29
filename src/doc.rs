//! The picture being edited: pixel operations and undo, without any X11.

use crate::draw::Rect;

/// Largest side of a picture; keeps memory bounded on a 256/512 MB machine.
pub const MAX_SIDE: usize = 2048;
/// Pixels kept for undo, about 32 MB.
const UNDO_PIXELS: usize = 8 << 20;

#[derive(Clone, PartialEq, Debug)]
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// How rectangles and ellipses are painted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fill {
    Outline,
    Both,
    Solid,
}

impl Bitmap {
    pub fn new(w: i32, h: i32, color: u32) -> Self {
        let (w, h) = (w.clamp(1, MAX_SIDE as i32), h.clamp(1, MAX_SIDE as i32));
        Bitmap { w, h, px: vec![color; (w * h) as usize] }
    }

    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    pub fn get(&self, x: i32, y: i32) -> Option<u32> {
        self.rect().contains(x, y).then(|| self.px[(y * self.w + x) as usize])
    }

    pub fn set(&mut self, x: i32, y: i32, c: u32) {
        if self.rect().contains(x, y) {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    pub fn fill_rect(&mut self, r: Rect, c: u32) {
        let r = intersect(r, self.rect());
        if r.w == 0 {
            return;
        }
        for y in r.y..r.y + r.h {
            let at = (y * self.w + r.x) as usize;
            self.px[at..at + r.w as usize].fill(c);
        }
    }

    /// A round dot of the given diameter; 1 is a single pixel.
    pub fn dot(&mut self, x: i32, y: i32, size: i32, c: u32) {
        if size <= 1 {
            return self.set(x, y, c);
        }
        let o = size / 2;
        for j in 0..size {
            for i in 0..size {
                // Distance from the centre of the dot, in half pixels.
                let (dx, dy) = (2 * i + 1 - size, 2 * j + 1 - size);
                if dx * dx + dy * dy <= size * size {
                    self.set(x - o + i, y - o + j, c);
                }
            }
        }
    }

    /// A square of the given side, as the eraser paints.
    pub fn square(&mut self, x: i32, y: i32, size: i32, c: u32) {
        self.fill_rect(Rect::new(x - size / 2, y - size / 2, size, size), c);
    }

    pub fn line(&mut self, a: (i32, i32), b: (i32, i32), size: i32, c: u32) {
        walk(a, b, |x, y| self.dot(x, y, size, c));
    }

    pub fn eraser_line(&mut self, a: (i32, i32), b: (i32, i32), size: i32, c: u32) {
        walk(a, b, |x, y| self.square(x, y, size, c));
    }

    /// A line whose width goes evenly from `sizes.0` to `sizes.1`, so that pen pressure
    /// shows as a taper and not as steps. `square` is the eraser's tip.
    pub fn taper(&mut self, a: (i32, i32), b: (i32, i32), sizes: (i32, i32), square: bool, c: u32) {
        let length = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
        walk(a, b, |x, y| {
            let done = (x - a.0).abs().max((y - a.1).abs());
            let size = sizes.0 + (sizes.1 - sizes.0) * done / length;
            if square { self.square(x, y, size, c) } else { self.dot(x, y, size, c) }
        });
    }

    pub fn rectangle(&mut self, r: Rect, size: i32, fill: Fill, fg: u32, bg: u32) {
        match fill {
            Fill::Solid => return self.fill_rect(r, fg),
            Fill::Both => self.fill_rect(r, bg),
            Fill::Outline => {}
        }
        let t = size.min(r.w).min(r.h);
        self.fill_rect(Rect::new(r.x, r.y, r.w, t), fg);
        self.fill_rect(Rect::new(r.x, r.y + r.h - t, r.w, t), fg);
        self.fill_rect(Rect::new(r.x, r.y, t, r.h), fg);
        self.fill_rect(Rect::new(r.x + r.w - t, r.y, t, r.h), fg);
    }

    /// The ellipse inscribed in `r`.
    pub fn ellipse(&mut self, r: Rect, size: i32, fill: Fill, fg: u32, bg: u32) {
        let inside = |x: i32, y: i32, shrink: i32| {
            let (a, b) = (f64::from(r.w) / 2.0 - f64::from(shrink), f64::from(r.h) / 2.0 - f64::from(shrink));
            if a <= 0.0 || b <= 0.0 {
                return false;
            }
            let dx = (f64::from(x - r.x) + 0.5 - f64::from(r.w) / 2.0) / a;
            let dy = (f64::from(y - r.y) + 0.5 - f64::from(r.h) / 2.0) / b;
            dx * dx + dy * dy <= 1.0
        };
        // The first and one past the last column of row `y` that lie inside. Worked out
        // from the equation and then settled by the test itself, one square root a row.
        let span = |y: i32, shrink: i32| -> (i32, i32) {
            let (a, b) = (f64::from(r.w) / 2.0 - f64::from(shrink), f64::from(r.h) / 2.0 - f64::from(shrink));
            if a <= 0.0 || b <= 0.0 {
                return (0, 0);
            }
            let dy = (f64::from(y - r.y) + 0.5 - f64::from(r.h) / 2.0) / b;
            let half = a * (1.0 - dy * dy).max(0.0).sqrt();
            let middle = f64::from(r.x) + f64::from(r.w) / 2.0 - 0.5;
            let (mut from, mut to) = ((middle - half).ceil() as i32, (middle + half).floor() as i32 + 1);
            while inside(from - 1, y, shrink) {
                from -= 1;
            }
            while from < to && !inside(from, y, shrink) {
                from += 1;
            }
            while inside(to, y, shrink) {
                to += 1;
            }
            while to > from && !inside(to - 1, y, shrink) {
                to -= 1;
            }
            (from, to)
        };
        let area = intersect(r, self.rect());
        for y in area.y..area.y + area.h {
            let (from, to) = span(y, 0);
            if from >= to {
                continue;
            }
            let row = |from: i32, to: i32| Rect::new(from, y, (to - from).max(0), 1);
            if fill == Fill::Solid {
                self.fill_rect(row(from, to), fg);
                continue;
            }
            // A thin border is what has a neighbour outside, so it has no gaps; a wide one
            // is what lies outside a smaller ellipse, so it keeps its thickness.
            let (core_from, core_to) = if size <= 1 {
                let (up, down) = (span(y - 1, 0), span(y + 1, 0));
                ((from + 1).max(up.0).max(down.0), (to - 1).min(up.1).min(down.1))
            } else {
                span(y, size)
            };
            if core_from >= core_to {
                self.fill_rect(row(from, to), fg);
                continue;
            }
            self.fill_rect(row(from, core_from), fg);
            self.fill_rect(row(core_to, to), fg);
            if fill == Fill::Both {
                self.fill_rect(row(core_from, core_to), bg);
            }
        }
    }

    /// Flood fill of the connected area with the colour under (x, y).
    pub fn flood(&mut self, x: i32, y: i32, c: u32) {
        let Some(old) = self.get(x, y) else { return };
        if old == c {
            return;
        }
        let (w, h) = (self.w as usize, self.h as usize);
        let mut stack = vec![(x as usize, y as usize)];
        while let Some((x, y)) = stack.pop() {
            let row = y * w;
            if self.px[row + x] != old {
                continue;
            }
            let mut left = x;
            while left > 0 && self.px[row + left - 1] == old {
                left -= 1;
            }
            let mut right = x + 1;
            while right < w && self.px[row + right] == old {
                right += 1;
            }
            self.px[row + left..row + right].fill(c);
            for ny in [y.checked_sub(1), (y + 1 < h).then_some(y + 1)].into_iter().flatten() {
                let mut open = false;
                for i in left..right {
                    let same = self.px[ny * w + i] == old;
                    if same && !open {
                        stack.push((i, ny));
                    }
                    open = same;
                }
            }
        }
    }

    /// Copy of the part of `r` inside the picture.
    pub fn crop(&self, r: Rect) -> Bitmap {
        let r = intersect(r, self.rect());
        let mut px = Vec::with_capacity((r.w * r.h) as usize);
        for y in r.y..r.y + r.h {
            let at = (y * self.w + r.x) as usize;
            px.extend_from_slice(&self.px[at..at + r.w as usize]);
        }
        Bitmap { w: r.w, h: r.h, px }
    }

    /// Takes the pixels of `r` back from `from`, a picture of the same size.
    pub fn restore(&mut self, from: &Bitmap, r: Rect) {
        let r = intersect(r, self.rect());
        if r.w == 0 {
            return;
        }
        for y in r.y..r.y + r.h {
            let at = (y * self.w + r.x) as usize..(y * self.w + r.x + r.w) as usize;
            self.px[at.clone()].copy_from_slice(&from.px[at]);
        }
    }

    pub fn paste(&mut self, from: &Bitmap, x: i32, y: i32) {
        let r = intersect(Rect::new(x, y, from.w, from.h), self.rect());
        for j in r.y..r.y + r.h {
            let at = (j * self.w + r.x) as usize;
            let src = ((j - y) * from.w + r.x - x) as usize;
            self.px[at..at + r.w as usize].copy_from_slice(&from.px[src..src + r.w as usize]);
        }
    }

    /// New size; the old picture stays at the top left.
    pub fn resized(&self, w: i32, h: i32, bg: u32) -> Bitmap {
        let mut out = Bitmap::new(w, h, bg);
        out.paste(self, 0, 0);
        out
    }

    pub fn flip(&mut self, horizontal: bool) {
        let w = self.w as usize;
        if horizontal {
            for row in self.px.chunks_exact_mut(w) {
                row.reverse();
            }
        } else {
            self.px = self.px.chunks_exact(w).rev().flatten().copied().collect();
        }
    }

    /// Rotated 90 degrees clockwise.
    pub fn rotated(&self) -> Bitmap {
        let mut px = Vec::with_capacity(self.px.len());
        for x in 0..self.w {
            for y in (0..self.h).rev() {
                px.push(self.px[(y * self.w + x) as usize]);
            }
        }
        Bitmap { w: self.h, h: self.w, px }
    }

    pub fn invert(&mut self) {
        for p in &mut self.px {
            *p ^= 0xffffff;
        }
    }

    /// Smallest rectangle that differs from `other` of the same size.
    fn difference(&self, other: &Bitmap) -> Option<Rect> {
        let w = self.w as usize;
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, 0, 0);
        for (y, (a, b)) in self.px.chunks_exact(w).zip(other.px.chunks_exact(w)).enumerate() {
            if a == b {
                continue;
            }
            x0 = x0.min((0..w).find(|&i| a[i] != b[i]).unwrap_or(w));
            x1 = x1.max((0..w).rev().find(|&i| a[i] != b[i]).map_or(0, |i| i + 1));
            if y1 == 0 {
                y0 = y;
            }
            y1 = y + 1;
        }
        (y1 > 0).then(|| Rect::new(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32))
    }
}

/// Bresenham's line.
fn walk(a: (i32, i32), b: (i32, i32), mut plot: impl FnMut(i32, i32)) {
    let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
    let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let (mut x, mut y, mut err) = (a.0, a.1, dx + dy);
    loop {
        plot(x, y);
        if (x, y) == b {
            break;
        }
        let e = 2 * err;
        if e >= dy {
            err += dy;
            x += sx;
        }
        if e <= dx {
            err += dx;
            y += sy;
        }
    }
}

pub fn intersect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let w = (a.x + a.w).min(b.x + b.w) - x;
    let h = (a.y + a.h).min(b.y + b.h) - y;
    Rect::new(x, y, w.max(0), h.max(0))
}

/// The rectangle with both points as corners, both included.
pub fn span(a: (i32, i32), b: (i32, i32)) -> Rect {
    Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1)
}

/// Boxes that together hold everything a line, rectangle or ellipse from `from` to `to`
/// paints. An outline is long and thin, so many small boxes are far less to redraw than
/// the one around all of it.
pub fn shape_parts(shape: Shape, from: (i32, i32), to: (i32, i32), size: i32) -> Vec<Rect> {
    /// About how long a piece of outline is.
    const PIECE: i32 = 48;
    let r = span(from, to);
    let grow = |a: Rect| Rect::new(a.x - size, a.y - size, a.w + 2 * size, a.h + 2 * size);
    let pieces = |a: (i32, i32), b: (i32, i32)| {
        let n = (a.0 - b.0).abs().max((a.1 - b.1).abs()) / PIECE + 1;
        let at = move |i: i32| (a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n);
        (0..n).map(move |i| grow(span(at(i), at(i + 1))))
    };
    let (x1, y1) = (r.x + r.w - 1, r.y + r.h - 1);
    match shape {
        Shape::Line => pieces(from, to).collect(),
        Shape::Frame => [((r.x, r.y), (x1, r.y)), ((r.x, y1), (x1, y1)), ((r.x, r.y), (r.x, y1)), ((x1, r.y), (x1, y1))]
            .into_iter()
            .flat_map(|(a, b)| pieces(a, b))
            .collect(),
        // A multiple of four steps, so that every arc only goes one way across and down
        // and the box of its ends holds it.
        Shape::Oval => {
            let n = 4 * ((r.w + r.h) / (2 * PIECE) + 1);
            let (a, b) = (f64::from(r.w) / 2.0, f64::from(r.h) / 2.0);
            let at = |i: i32| {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                let (x, y) = (f64::from(r.x) + a + a * angle.cos(), f64::from(r.y) + b + b * angle.sin());
                (x.round() as i32, y.round() as i32)
            };
            (0..n).map(|i| grow(span(at(i), at(i + 1)))).collect()
        }
        Shape::Filled => vec![grow(r)],
    }
}

/// How the outline of a shape runs.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Line,
    Frame,
    Oval,
    /// Filled inside, so the whole box changes.
    Filled,
}

/// Old pixels as kept for undo. Drawings are mostly runs of one colour, which take far
/// less room as such, so that many strokes do not fill the small memory of a Pi 1.
enum Saved {
    Runs { w: i32, h: i32, runs: Vec<(u32, u32)> },
    Plain(Bitmap),
}

impl Saved {
    fn new(image: Bitmap) -> Saved {
        // A run takes the room of two pixels; give up once plain is smaller.
        let limit = image.px.len() / 2;
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for &colour in &image.px {
            match runs.last_mut() {
                Some((last, n)) if *last == colour => *n += 1,
                _ => {
                    if runs.len() >= limit {
                        return Saved::Plain(image);
                    }
                    runs.push((colour, 1));
                }
            }
        }
        runs.shrink_to_fit();
        Saved::Runs { w: image.w, h: image.h, runs }
    }

    fn size(&self) -> (i32, i32) {
        match self {
            Saved::Runs { w, h, .. } => (*w, *h),
            Saved::Plain(image) => (image.w, image.h),
        }
    }

    fn into_bitmap(self) -> Bitmap {
        match self {
            Saved::Plain(image) => image,
            Saved::Runs { w, h, runs } => {
                let mut px = Vec::with_capacity((w * h) as usize);
                for (colour, n) in runs {
                    px.resize(px.len() + n as usize, colour);
                }
                Bitmap { w, h, px }
            }
        }
    }
}

/// What brings a picture back to an earlier state.
enum Step {
    /// Old pixels of one area, for a change that kept the size.
    Area { x: i32, y: i32, old: Saved },
    Whole(Saved),
}

impl Step {
    /// The room it takes, counted in pixels.
    fn pixels(&self) -> usize {
        match self {
            Step::Area { old, .. } | Step::Whole(old) => match old {
                Saved::Runs { runs, .. } => 2 * runs.len(),
                Saved::Plain(image) => image.px.len(),
            },
        }
    }

    /// The step that turns `now` back into `before`, or nothing if they are equal.
    fn between(before: &Bitmap, now: &Bitmap) -> Option<Step> {
        if (before.w, before.h) != (now.w, now.h) {
            return Some(Step::Whole(Saved::new(before.clone())));
        }
        let r = before.difference(now)?;
        Some(Step::Area { x: r.x, y: r.y, old: Saved::new(before.crop(r)) })
    }

    /// Applies the step and returns its opposite.
    fn apply(self, image: &mut Bitmap) -> Step {
        match self {
            Step::Area { x, y, old } => {
                let (w, h) = old.size();
                let now = Saved::new(image.crop(Rect::new(x, y, w, h)));
                image.paste(&old.into_bitmap(), x, y);
                Step::Area { x, y, old: now }
            }
            Step::Whole(old) => Step::Whole(Saved::new(std::mem::replace(image, old.into_bitmap()))),
        }
    }
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    /// Records the change from `before` to `now`. Returns whether there was one.
    pub fn record(&mut self, before: &Bitmap, now: &Bitmap) -> bool {
        let Some(step) = Step::between(before, now) else { return false };
        self.redo.clear();
        self.undo.push(step);
        let mut total: usize = self.undo.iter().map(Step::pixels).sum();
        // The latest step is always kept.
        while total > UNDO_PIXELS && self.undo.len() > 1 {
            total -= self.undo.remove(0).pixels();
        }
        true
    }

    pub fn undo(&mut self, image: &mut Bitmap) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        self.redo.push(step.apply(image));
        true
    }

    pub fn redo(&mut self, image: &mut Bitmap) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        self.undo.push(step.apply(image));
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipse_by_rows_matches_testing_every_pixel() {
        for (w, h) in (1..48).flat_map(|w| (1..48).map(move |h| (w, h))) {
            for (size, fill) in [1, 2, 4, 8].iter().flat_map(|&s| [Fill::Outline, Fill::Both, Fill::Solid].map(|f| (s, f))) {
                // Partly outside the picture, too.
                let r = Rect::new(-3, 2, w, h);
                let mut fast = Bitmap::new(40, 40, 0);
                fast.ellipse(r, size, fill, 1, 2);
                let inside = |x: i32, y: i32, shrink: i32| {
                    let (a, b) = (f64::from(w) / 2.0 - f64::from(shrink), f64::from(h) / 2.0 - f64::from(shrink));
                    let dx = (f64::from(x - r.x) + 0.5 - f64::from(w) / 2.0) / a;
                    let dy = (f64::from(y - r.y) + 0.5 - f64::from(h) / 2.0) / b;
                    a > 0.0 && b > 0.0 && dx * dx + dy * dy <= 1.0
                };
                let mut slow = Bitmap::new(40, 40, 0);
                for y in 0..40 {
                    for x in (0..40).filter(|&x| r.contains(x, y) && inside(x, y, 0)) {
                        let core = if size <= 1 {
                            [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().all(|d| inside(x + d.0, y + d.1, 0))
                        } else {
                            inside(x, y, size)
                        };
                        match fill {
                            Fill::Solid => slow.set(x, y, 1),
                            _ if !core => slow.set(x, y, 1),
                            Fill::Both => slow.set(x, y, 2),
                            Fill::Outline => {}
                        }
                    }
                }
                assert!(fast.px == slow.px, "{w}x{h} size {size} {}", fill as usize);
            }
        }
    }

    #[test]
    fn the_boxes_of_a_shape_hold_all_it_paints() {
        let ends = [(5, 5), (290, 7), (8, 180), (250, 190), (100, 100), (-30, 60), (320, 220), (6, 6)];
        for (from, to) in ends.iter().flat_map(|&a| ends.iter().map(move |&b| (a, b))) {
            for size in [1, 2, 4, 8] {
                for shape in [Shape::Line, Shape::Frame, Shape::Oval, Shape::Filled] {
                    let mut b = Bitmap::new(300, 200, 0);
                    match shape {
                        Shape::Line => b.line(from, to, size, 1),
                        Shape::Frame => b.rectangle(span(from, to), size, Fill::Outline, 1, 2),
                        Shape::Oval => b.ellipse(span(from, to), size, Fill::Outline, 1, 2),
                        Shape::Filled => b.ellipse(span(from, to), size, Fill::Both, 1, 2),
                    }
                    for part in shape_parts(shape, from, to, size) {
                        b.restore(&Bitmap::new(300, 200, 0), part);
                    }
                    assert!(b.px.iter().all(|&p| p == 0), "{shape:?} {from:?} {to:?} size {size}");
                }
            }
        }
    }

    #[test]
    fn keeps_old_pixels_in_little_room() {
        let mut drawing = Bitmap::new(100, 100, 1);
        drawing.line((0, 0), (99, 99), 2, 2);
        let saved = Saved::new(drawing.clone());
        assert!(matches!(&saved, Saved::Runs { runs, .. } if runs.len() < 400));
        assert!(saved.into_bitmap().px == drawing.px);
        // Every pixel different: kept as it is.
        let noise = Bitmap { w: 4, h: 4, px: (0..16).collect() };
        let saved = Saved::new(noise.clone());
        assert!(matches!(saved, Saved::Plain(_)));
        assert!(saved.into_bitmap().px == noise.px);
    }

    #[test]
    fn flood_stays_inside_the_outline() {
        let mut b = Bitmap::new(9, 9, 0);
        b.rectangle(Rect::new(1, 1, 7, 7), 1, Fill::Outline, 1, 2);
        b.flood(4, 4, 3);
        assert_eq!((b.get(2, 2), b.get(6, 6), b.get(1, 1), b.get(0, 0)), (Some(3), Some(3), Some(1), Some(0)));
        b.flood(0, 0, 4);
        assert_eq!(b.px.iter().filter(|&&p| p == 4).count(), 81 - 49);
    }

    #[test]
    fn a_taper_widens_along_the_line() {
        let mut b = Bitmap::new(40, 20, 0);
        b.taper((5, 10), (30, 10), (1, 9), false, 1);
        let width = |x: i32| (0..20).filter(|&y| b.get(x, y) == Some(1)).count();
        assert_eq!(width(5), 1);
        assert!(width(18) > 2 && width(18) < 9, "{}", width(18));
        assert_eq!(width(30), 9);
        // A single point is a dot of the newer width.
        let mut b = Bitmap::new(9, 9, 0);
        b.taper((4, 4), (4, 4), (3, 3), true, 1);
        assert_eq!(b.px.iter().filter(|&&p| p == 1).count(), 9);
    }

    #[test]
    fn shapes_clip_and_fill() {
        let mut b = Bitmap::new(8, 8, 0);
        b.ellipse(Rect::new(0, 0, 8, 8), 1, Fill::Both, 1, 2);
        assert_eq!((b.get(0, 0), b.get(3, 0), b.get(3, 3)), (Some(0), Some(1), Some(2)));
        b.line((-5, -5), (20, 20), 3, 7);
        assert_eq!(b.get(7, 7), Some(7));
        b.ellipse(Rect::new(-4, -4, 30, 30), 8, Fill::Outline, 1, 2);
    }

    #[test]
    fn rotation_and_flips() {
        let mut b = Bitmap { w: 3, h: 2, px: vec![1, 2, 3, 4, 5, 6] };
        assert_eq!(b.rotated().px, [4, 1, 5, 2, 6, 3]);
        b.flip(true);
        assert_eq!(b.px, [3, 2, 1, 6, 5, 4]);
        b.flip(false);
        assert_eq!(b.px, [6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn undo_and_redo_including_size_changes() {
        let mut history = History::default();
        let mut image = Bitmap::new(4, 4, 0);
        let first = image.clone();
        assert!(!history.record(&first, &image));
        image.set(2, 3, 5);
        assert!(history.record(&first, &image));
        let second = image.clone();
        image = image.resized(6, 2, 9);
        assert!(history.record(&second, &image));
        let third = image.clone();
        assert!(history.undo(&mut image));
        assert_eq!(image, second);
        assert!(history.undo(&mut image));
        assert_eq!(image, first);
        assert!(!history.undo(&mut image));
        assert!(history.redo(&mut image) && history.redo(&mut image));
        assert_eq!(image, third);
    }
}
