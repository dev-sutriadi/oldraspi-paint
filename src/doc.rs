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
        let area = intersect(r, self.rect());
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                if !inside(x, y, 0) {
                    continue;
                }
                // A thin border is what has a neighbour outside, so it has no gaps; a wide one
                // is what lies outside a smaller ellipse, so it keeps its thickness.
                let core = if size <= 1 {
                    inside(x - 1, y, 0) && inside(x + 1, y, 0) && inside(x, y - 1, 0) && inside(x, y + 1, 0)
                } else {
                    inside(x, y, size)
                };
                match fill {
                    Fill::Solid => self.set(x, y, fg),
                    _ if !core => self.set(x, y, fg),
                    Fill::Both => self.set(x, y, bg),
                    Fill::Outline => {}
                }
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

/// What brings a picture back to an earlier state.
enum Step {
    /// Old pixels of one area, for a change that kept the size.
    Area { x: i32, y: i32, old: Bitmap },
    Whole(Bitmap),
}

impl Step {
    fn pixels(&self) -> usize {
        match self {
            Step::Area { old, .. } | Step::Whole(old) => old.px.len(),
        }
    }

    /// The step that turns `now` back into `before`, or nothing if they are equal.
    fn between(before: &Bitmap, now: &Bitmap) -> Option<Step> {
        if (before.w, before.h) != (now.w, now.h) {
            return Some(Step::Whole(before.clone()));
        }
        let r = before.difference(now)?;
        Some(Step::Area { x: r.x, y: r.y, old: before.crop(r) })
    }

    /// Applies the step and returns its opposite.
    fn apply(self, image: &mut Bitmap) -> Step {
        match self {
            Step::Area { x, y, old } => {
                let now = image.crop(Rect::new(x, y, old.w, old.h));
                image.paste(&old, x, y);
                Step::Area { x, y, old: now }
            }
            Step::Whole(old) => Step::Whole(std::mem::replace(image, old)),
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
