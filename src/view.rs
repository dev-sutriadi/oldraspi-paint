//! Where everything sits in the window, and how it is drawn.

use crate::doc::{intersect, Bitmap};
use crate::draw::{Canvas, Fonts, Rect, DARK, FACE, HILITE, LIGHT, SHADOW};
use crate::icons;
use crate::menu::{tr, MENU_H};
use crate::scroll::{ScrollBar, BAR};
use crate::Tool;

/// Zoom steps in percent. Positions and sizes go through `shown` and `pixel`.
pub const ZOOMS: [i32; 7] = [25, 50, 100, 200, 400, 600, 800];
/// The step that shows the picture at its own size.
pub const ACTUAL: usize = 2;

/// Screen pixels that `n` picture pixels take at `zoom` percent.
pub fn shown(n: i32, zoom: i32) -> i32 {
    (n * zoom).div_euclid(100)
}

/// The picture pixel that lies `d` screen pixels from the picture corner.
pub fn pixel(d: i32, zoom: i32) -> i32 {
    (d * 100).div_euclid(zoom)
}
/// Line widths; the eraser is twice as wide.
pub const SIZES: [i32; 4] = [1, 2, 4, 8];
pub const TEXT_SIZES: [i32; 4] = [12, 16, 24, 32];

pub const PALETTE: [u32; 28] = ruztpi_dialog::COLORS;

const TOOLBOX_W: i32 = 56;
const COLORS_H: i32 = 40;
const STATUS_H: i32 = 20;
const SWATCH: i32 = 16;
/// Space around the picture inside the workspace, wide enough for the resize handles.
pub const MARGIN: i32 = 7;
const HANDLE: i32 = 5;
const WORKSPACE: u32 = 0x808080;
const OPTION_H: i32 = 16;

/// Window size that shows the whole picture at actual size.
pub fn window_for(image: &Bitmap) -> (i32, i32) {
    (image.w + TOOLBOX_W + 2 * MARGIN + 4, image.h + MENU_H + COLORS_H + STATUS_H + 2 * MARGIN + 4)
}

/// The squares beside the picture that change the canvas size when dragged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handle {
    Right,
    Bottom,
    Corner,
}

impl Handle {
    pub const ALL: [Handle; 3] = [Handle::Right, Handle::Bottom, Handle::Corner];

    /// Whether dragging it changes the width, and the height.
    pub fn moves(self) -> (bool, bool) {
        (self != Handle::Bottom, self != Handle::Right)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Tool(Tool),
    Option(usize),
    Color(usize),
    Swap,
    Canvas,
}

pub struct Layout {
    h: i32,
    /// Picture area without scroll bars.
    pub view: Rect,
    /// Size of the scaled picture with its margin.
    pub content: (i32, i32),
    across: bool,
    down: bool,
}

impl Layout {
    pub fn new(w: i32, h: i32, image: &Bitmap, zoom: i32) -> Layout {
        let area = Rect::new(
            TOOLBOX_W + 2,
            MENU_H + 2,
            (w - TOOLBOX_W - 4).max(1),
            (h - MENU_H - COLORS_H - STATUS_H - 4).max(1),
        );
        let content = (shown(image.w, zoom) + 2 * MARGIN, shown(image.h, zoom) + 2 * MARGIN);
        // One scroll bar takes room that can make the other necessary.
        let across = content.0 > area.w || (content.1 > area.h && content.0 > area.w - BAR);
        let down = content.1 > area.h || (across && content.1 > area.h - BAR);
        let view = Rect::new(
            area.x,
            area.y,
            (area.w - if down { BAR } else { 0 }).max(1),
            (area.h - if across { BAR } else { 0 }).max(1),
        );
        Layout { h, view, content, across, down }
    }

    /// Window position of picture pixel (0, 0).
    pub fn origin(&self, scroll: (i32, i32)) -> (i32, i32) {
        (self.view.x + MARGIN - scroll.0, self.view.y + MARGIN - scroll.1)
    }

    /// The square of a handle, just outside the picture.
    fn handle_rect(&self, handle: Handle, scroll: (i32, i32)) -> Rect {
        let (x, y) = self.origin(scroll);
        let (w, h) = (self.content.0 - 2 * MARGIN, self.content.1 - 2 * MARGIN);
        let (hx, hy) = match handle {
            Handle::Right => (x + w, y + (h - HANDLE) / 2),
            Handle::Bottom => (x + (w - HANDLE) / 2, y + h),
            Handle::Corner => (x + w, y + h),
        };
        Rect::new(hx, hy, HANDLE, HANDLE)
    }

    /// The handle under the pointer. It is a little easier to hit than it looks,
    /// without taking any pixel of the picture away from the tools.
    pub fn handle_at(&self, x: i32, y: i32, scroll: (i32, i32)) -> Option<Handle> {
        if !self.view.contains(x, y) {
            return None;
        }
        Handle::ALL.into_iter().find(|&handle| {
            let r = self.handle_rect(handle, scroll);
            let (across, down) = handle.moves();
            // Extra room along the edge for the side handles, and outward for all.
            let (ex, ey) = (if across { 0 } else { 3 }, if down { 0 } else { 3 });
            Rect::new(r.x - ex, r.y - ey, r.w + 2 * ex + 2 * i32::from(across), r.h + 2 * ey + 2 * i32::from(down))
                .contains(x, y)
        })
    }

    pub fn scroll_bar(&self, vertical: bool, scroll: (i32, i32)) -> Option<ScrollBar> {
        let v = self.view;
        if !(if vertical { self.down } else { self.across }) {
            return None;
        }
        Some(if vertical {
            let rect = Rect::new(v.x + v.w, v.y, BAR, v.h);
            ScrollBar { rect, vertical, total: self.content.1, page: v.h, pos: scroll.1 }
        } else {
            let rect = Rect::new(v.x, v.y + v.h, v.w, BAR);
            ScrollBar { rect, vertical, total: self.content.0, page: v.w, pos: scroll.0 }
        })
    }

    fn tool_rect(i: usize) -> Rect {
        Rect::new(3 + (i as i32 % 2) * 25, MENU_H + 3 + (i as i32 / 2) * 25, 25, 25)
    }

    /// Box below the tools with the choices of the current tool.
    fn options_rect() -> Rect {
        Rect::new(3, MENU_H + 3 + 6 * 25 + 4, 50, 7 * OPTION_H + 4)
    }

    fn option_rect(i: usize) -> Rect {
        let r = Self::options_rect();
        Rect::new(r.x + 2, r.y + 2 + i as i32 * OPTION_H, r.w - 4, OPTION_H)
    }

    fn color_rect(&self, i: usize) -> Rect {
        let top = self.h - STATUS_H - COLORS_H + 4;
        Rect::new(TOOLBOX_W + 4 + (i as i32 % 14) * SWATCH, top + (i as i32 / 14) * SWATCH, SWATCH, SWATCH)
    }

    fn current_rect(&self) -> Rect {
        Rect::new(12, self.h - STATUS_H - COLORS_H + 4, 32, 32)
    }

    pub fn spot(&self, x: i32, y: i32) -> Option<Spot> {
        if let Some(i) = (0..Tool::ALL.len()).find(|&i| Self::tool_rect(i).contains(x, y)) {
            return Some(Spot::Tool(Tool::ALL[i]));
        }
        if let Some(i) = (0..7).find(|&i| Self::option_rect(i).contains(x, y)) {
            return Some(Spot::Option(i));
        }
        if let Some(i) = (0..PALETTE.len()).find(|&i| self.color_rect(i).contains(x, y)) {
            return Some(Spot::Color(i));
        }
        if self.current_rect().contains(x, y) {
            return Some(Spot::Swap);
        }
        self.view.contains(x, y).then_some(Spot::Canvas)
    }
}

/// The workspace with the visible part of the picture.
pub fn draw_picture(c: &mut Canvas, l: &Layout, image: &Bitmap, zoom: i32, scroll: (i32, i32), grid: bool) {
    let v = l.view;
    let area = Rect::new(TOOLBOX_W, MENU_H, c.w - TOOLBOX_W, (c.h - MENU_H - COLORS_H - STATUS_H).max(4));
    c.field(area, WORKSPACE);
    c.fill(v, WORKSPACE);
    draw_pixels(c, v, l.origin(scroll), image, zoom, grid);
}

/// The picture and its grid, as far as they lie inside `clip`.
fn draw_pixels(c: &mut Canvas, clip: Rect, origin: (i32, i32), image: &Bitmap, zoom: i32, grid: bool) {
    sample(c, clip, origin, image, (0, 0), zoom);
    if grid && zoom >= 400 {
        let scale = zoom / 100;
        let shown = intersect(Rect::new(origin.0, origin.1, shown(image.w, zoom), shown(image.h, zoom)), clip);
        let first = |from: i32, origin: i32| from + (scale - (from - origin).rem_euclid(scale)) % scale;
        let mut x = first(shown.x, origin.0);
        while x < shown.x + shown.w {
            c.fill(Rect::new(x, shown.y, 1, shown.h), WORKSPACE);
            x += scale;
        }
        let mut y = first(shown.y, origin.1);
        while y < shown.y + shown.h {
            c.fill(Rect::new(shown.x, y, shown.w, 1), WORKSPACE);
            y += scale;
        }
    }
}

/// Redraws only the picture pixels in `part`, while a stroke is being painted.
/// Returns the rectangle of the window that changed.
pub fn draw_changed(
    c: &mut Canvas,
    l: &Layout,
    image: &Bitmap,
    zoom: i32,
    scroll: (i32, i32),
    grid: bool,
    part: Rect,
) -> Rect {
    let part = intersect(part, image.rect());
    let origin = l.origin(scroll);
    // One pixel more on the far sides makes up for rounding at small zooms.
    let (x0, y0) = (origin.0 + shown(part.x, zoom), origin.1 + shown(part.y, zoom));
    let (x1, y1) = (origin.0 + shown(part.x + part.w, zoom) + 1, origin.1 + shown(part.y + part.h, zoom) + 1);
    let picture = Rect::new(origin.0, origin.1, shown(image.w, zoom), shown(image.h, zoom));
    let clip = intersect(intersect(Rect::new(x0, y0, x1 - x0, y1 - y0), picture), l.view);
    let clip = intersect(clip, Rect::new(0, 0, c.w, c.h));
    draw_pixels(c, clip, origin, image, zoom, grid);
    clip
}

pub fn draw_handles(c: &mut Canvas, l: &Layout, scroll: (i32, i32)) {
    for handle in Handle::ALL {
        let r = intersect(l.handle_rect(handle, scroll), l.view);
        c.fill(r, LIGHT);
        c.fill(intersect(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), l.view), HILITE);
    }
}

/// Scaled pixels of `part`, whose corner is at picture position `at`, clipped to the view.
pub fn draw_part(c: &mut Canvas, l: &Layout, origin: (i32, i32), part: &Bitmap, at: (i32, i32), zoom: i32) {
    sample(c, l.view, origin, part, at, zoom);
}

fn sample(c: &mut Canvas, clip: Rect, origin: (i32, i32), part: &Bitmap, at: (i32, i32), zoom: i32) {
    let (left, top) = (origin.0 + shown(at.0, zoom), origin.1 + shown(at.1, zoom));
    let size = (shown(at.0 + part.w, zoom) - shown(at.0, zoom), shown(at.1 + part.h, zoom) - shown(at.1, zoom));
    let r = intersect(intersect(Rect::new(left, top, size.0, size.1), clip), Rect::new(0, 0, c.w, c.h));
    if r.w == 0 || r.h == 0 {
        return;
    }
    // Sampled from the picture corner, so that floating pixels line up with those below.
    let source = |d: i32, at: i32, len: i32| (pixel(d, zoom) - at).clamp(0, len - 1);
    // The Pi 1 has no divide instruction, so the columns are worked out once, and at
    // actual size whole rows are copied.
    let columns: Vec<usize> = if zoom == 100 {
        Vec::new()
    } else {
        (r.x..r.x + r.w).map(|x| source(x - origin.0, at.0, part.w) as usize).collect()
    };
    for y in r.y..r.y + r.h {
        let row = (source(y - origin.1, at.1, part.h) * part.w) as usize;
        let out = (y * c.w + r.x) as usize;
        let out = &mut c.px[out..out + r.w as usize];
        if zoom == 100 {
            let from = row + (r.x - left) as usize;
            out.copy_from_slice(&part.px[from..from + out.len()]);
        } else {
            for (to, &x) in out.iter_mut().zip(&columns) {
                *to = part.px[row + x];
            }
        }
    }
}

/// Dashed frame of the selection.
pub fn marquee(c: &mut Canvas, l: &Layout, origin: (i32, i32), r: Rect, zoom: i32) {
    let v = l.view;
    let (x0, y0) = (origin.0 + shown(r.x, zoom), origin.1 + shown(r.y, zoom));
    let (x1, y1) = (origin.0 + shown(r.x + r.w, zoom) - 1, origin.1 + shown(r.y + r.h, zoom) - 1);
    let mut dot = |x: i32, y: i32| {
        if v.contains(x, y) {
            c.set(x, y, if (x + y).rem_euclid(8) < 4 { HILITE } else { LIGHT });
        }
    };
    for x in x0.max(v.x)..=x1.min(v.x + v.w) {
        dot(x, y0);
        dot(x, y1);
    }
    for y in y0.max(v.y)..=y1.min(v.y + v.h) {
        dot(x0, y);
        dot(x1, y);
    }
}

/// The tools and, below them, the choices of the current one. `chosen` lists selected rows.
pub fn draw_toolbox(c: &mut Canvas, f: &mut Fonts, l: &Layout, tool: Tool, chosen: &[usize]) {
    let bottom = l.h - STATUS_H - COLORS_H;
    c.fill(Rect::new(0, MENU_H, TOOLBOX_W, (bottom - MENU_H).max(0)), FACE);
    c.rule(0, MENU_H, TOOLBOX_W);
    for (i, t) in Tool::ALL.iter().enumerate() {
        let r = Layout::tool_rect(i);
        let on = *t == tool;
        if on {
            c.fill(r, LIGHT);
            c.pressed(r);
        } else {
            c.raised(r);
        }
        let push = i32::from(on);
        c.art(r.x + 4 + push, r.y + 4 + push, &icons::TOOLS[i], icons::color);
    }
    let rows: Vec<(String, i32)> = match tool {
        // Text, and the height of a sample bar (0 for none).
        Tool::Brush | Tool::Line => SIZES.iter().map(|&s| (String::new(), s)).collect(),
        Tool::Eraser => SIZES.iter().map(|&s| (String::new(), s * 2)).collect(),
        Tool::Rectangle | Tool::Ellipse => [tr("Garis", "Line"), tr("+Isi", "+Fill"), tr("Penuh", "Solid")]
            .iter()
            .map(|s| (s.to_string(), 0))
            .chain(SIZES.iter().map(|&s| (String::new(), s)))
            .collect(),
        Tool::Text => TEXT_SIZES.iter().map(|s| (format!("{s} px"), 0)).collect(),
        Tool::Zoom => ZOOMS.iter().map(|z| (format!("{z}%"), 0)).collect(),
        _ => return,
    };
    c.field(Layout::options_rect(), FACE);
    for (i, (text, bar)) in rows.iter().enumerate() {
        let r = Layout::option_rect(i);
        let on = chosen.contains(&i);
        if on {
            c.fill(r, HILITE);
        }
        let ink = if on { LIGHT } else { DARK };
        if *bar > 0 {
            let h = (*bar).min(r.h - 2);
            c.fill(Rect::new(r.x + 8, r.y + (r.h - h) / 2, r.w - 16, h), ink);
        } else {
            let x = r.x + (r.w - f.width(text)) / 2;
            f.text(c, x, r.y + 1, text, ink);
        }
    }
}

pub fn draw_palette(c: &mut Canvas, l: &Layout, palette: &[u32; 28], fg: u32, bg: u32) {
    let top = l.h - STATUS_H - COLORS_H;
    c.fill(Rect::new(0, top, c.w, COLORS_H), FACE);
    let cur = l.current_rect();
    c.field(Rect::new(cur.x - 2, cur.y - 2, cur.w + 4, cur.h + 4), 0xe0e0e0);
    let back = Rect::new(cur.x + 11, cur.y + 11, 20, 20);
    c.fill(back, bg);
    c.raised(back);
    let front = Rect::new(cur.x + 1, cur.y + 1, 20, 20);
    c.fill(front, fg);
    c.raised(front);
    for (i, &color) in palette.iter().enumerate() {
        let r = l.color_rect(i);
        c.fill(r, color);
        c.sunken(r);
        c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, 1), SHADOW);
    }
}

/// Where the tools and the colours are.
pub fn panels(c: &Canvas) -> [Rect; 2] {
    let bottom = (c.h - STATUS_H - COLORS_H).max(MENU_H);
    let whole = Rect::new(0, 0, c.w, c.h);
    [Rect::new(0, MENU_H, TOOLBOX_W, bottom - MENU_H), Rect::new(0, bottom, c.w, COLORS_H)].map(|r| intersect(r, whole))
}

pub fn draw_status(c: &mut Canvas, f: &mut Fonts, hint: &str, cells: [&str; 4]) -> Rect {
    let y = c.h - STATUS_H;
    c.fill(Rect::new(0, y, c.w, STATUS_H), FACE);
    let mut right = c.w - 2;
    for (text, width) in cells.iter().zip([72, 72, 72, 44]).rev() {
        let r = Rect::new(right - width, y + 2, width, STATUS_H - 3);
        c.sunken(r);
        let text = f.fit(text, width - 8);
        f.text(c, r.x + 4, r.y + 1, &text, DARK);
        right -= width + 2;
    }
    let r = Rect::new(2, y + 2, (right - 2).max(8), STATUS_H - 3);
    c.sunken(r);
    let text = f.fit(hint, r.w - 8);
    f.text(c, r.x + 4, r.y + 1, &text, DARK);
    intersect(Rect::new(0, y, c.w, STATUS_H), Rect::new(0, 0, c.w, c.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_fits_the_smallest_window() {
        let l = Layout::new(crate::x::MIN_W, crate::x::MIN_H, &Bitmap::new(640, 400, 0), 100);
        let toolbox_end = Layout::options_rect().y + Layout::options_rect().h;
        assert!(toolbox_end <= crate::x::MIN_H - STATUS_H - COLORS_H, "{toolbox_end}");
        assert!(l.color_rect(27).x + SWATCH <= crate::x::MIN_W);
        assert!(l.scroll_bar(false, (0, 0)).is_some() && l.scroll_bar(true, (0, 0)).is_some());
    }

    #[test]
    fn handles_sit_outside_the_picture() {
        let image = Bitmap::new(50, 40, 0);
        let l = Layout::new(500, 400, &image, 200);
        let (x, y) = l.origin((0, 0));
        assert_eq!(l.handle_at(x + 100, y + 40, (0, 0)), Some(Handle::Right));
        assert_eq!(l.handle_at(x + 50, y + 80, (0, 0)), Some(Handle::Bottom));
        assert_eq!(l.handle_at(x + 102, y + 82, (0, 0)), Some(Handle::Corner));
        for inside in [(99, 40), (50, 79), (99, 79)] {
            assert_eq!(l.handle_at(x + inside.0, y + inside.1, (0, 0)), None);
        }
    }

    #[test]
    fn large_zoom_and_offsets_stay_inside_the_canvas() {
        let image = Bitmap::new(50, 40, 7);
        let l = Layout::new(500, 400, &image, 800);
        let mut c = Canvas::new(500, 400);
        draw_picture(&mut c, &l, &image, 800, (100, 90), true);
        marquee(&mut c, &l, l.origin((100, 90)), Rect::new(-10, -10, 200, 200), 800);
        draw_part(&mut c, &l, l.origin((0, 0)), &image, (-1000, 1000), 800);
    }

    #[test]
    fn a_small_zoom_shows_the_whole_of_a_large_picture() {
        let mut image = Bitmap::new(1600, 1200, 7);
        image.set(1596, 1196, 9);
        let l = Layout::new(500, 400, &image, 25);
        assert_eq!(l.content, (400 + 2 * MARGIN, 300 + 2 * MARGIN));
        let mut c = Canvas::new(500, 400);
        let origin = l.origin((0, 0));
        draw_picture(&mut c, &l, &image, 25, (0, 0), true);
        let at = |x: i32, y: i32| c.px[((origin.1 + y) * c.w + origin.0 + x) as usize];
        assert_eq!((at(0, 0), at(399, 299)), (7, 9));
        assert_eq!((pixel(399, 25), pixel(-1, 25), pixel(9, 200), shown(3, 50)), (1596, -4, 4, 1));
    }
}
