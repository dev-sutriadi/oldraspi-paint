//! Where everything sits in the window, and how it is drawn.

use crate::doc::{intersect, Bitmap};
use crate::draw::{Canvas, Fonts, Rect, DARK, FACE, HILITE, LIGHT, SHADOW};
use crate::icons;
use crate::menu::{tr, MENU_H};
use crate::scroll::{ScrollBar, BAR};
use crate::Tool;

pub const ZOOMS: [i32; 5] = [1, 2, 4, 6, 8];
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
    pub fn new(w: i32, h: i32, image: &Bitmap, scale: i32) -> Layout {
        let area = Rect::new(
            TOOLBOX_W + 2,
            MENU_H + 2,
            (w - TOOLBOX_W - 4).max(1),
            (h - MENU_H - COLORS_H - STATUS_H - 4).max(1),
        );
        let content = (image.w * scale + 2 * MARGIN, image.h * scale + 2 * MARGIN);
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
pub fn draw_picture(c: &mut Canvas, l: &Layout, image: &Bitmap, scale: i32, scroll: (i32, i32), grid: bool) {
    let v = l.view;
    let area = Rect::new(TOOLBOX_W, MENU_H, c.w - TOOLBOX_W, (c.h - MENU_H - COLORS_H - STATUS_H).max(4));
    c.field(area, WORKSPACE);
    c.fill(v, WORKSPACE);
    let origin = l.origin(scroll);
    draw_part(c, l, origin, image, (0, 0), scale);
    if grid && scale >= 4 {
        let shown = intersect(Rect::new(origin.0, origin.1, image.w * scale, image.h * scale), v);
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

pub fn draw_handles(c: &mut Canvas, l: &Layout, scroll: (i32, i32)) {
    for handle in Handle::ALL {
        let r = intersect(l.handle_rect(handle, scroll), l.view);
        c.fill(r, LIGHT);
        c.fill(intersect(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), l.view), HILITE);
    }
}

/// Scaled pixels of `part`, whose corner is at picture position `at`, clipped to the view.
pub fn draw_part(c: &mut Canvas, l: &Layout, origin: (i32, i32), part: &Bitmap, at: (i32, i32), scale: i32) {
    let (left, top) = (origin.0 + at.0 * scale, origin.1 + at.1 * scale);
    let r = intersect(intersect(Rect::new(left, top, part.w * scale, part.h * scale), l.view), Rect::new(0, 0, c.w, c.h));
    for y in r.y..r.y + r.h {
        let row = (((y - top) / scale) * part.w) as usize;
        let out = (y * c.w) as usize;
        for x in r.x..r.x + r.w {
            c.px[out + x as usize] = part.px[row + ((x - left) / scale) as usize];
        }
    }
}

/// Dashed frame of the selection.
pub fn marquee(c: &mut Canvas, l: &Layout, origin: (i32, i32), r: Rect, scale: i32) {
    let v = l.view;
    let (x0, y0) = (origin.0 + r.x * scale, origin.1 + r.y * scale);
    let (x1, y1) = (x0 + r.w * scale - 1, y0 + r.h * scale - 1);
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
        Tool::Zoom => ZOOMS.iter().map(|z| (format!("{z}x"), 0)).collect(),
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

pub fn draw_status(c: &mut Canvas, f: &mut Fonts, hint: &str, cells: [&str; 4]) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_fits_the_smallest_window() {
        let l = Layout::new(crate::x::MIN_W, crate::x::MIN_H, &Bitmap::new(640, 400, 0), 1);
        let toolbox_end = Layout::options_rect().y + Layout::options_rect().h;
        assert!(toolbox_end <= crate::x::MIN_H - STATUS_H - COLORS_H, "{toolbox_end}");
        assert!(l.color_rect(27).x + SWATCH <= crate::x::MIN_W);
        assert!(l.scroll_bar(false, (0, 0)).is_some() && l.scroll_bar(true, (0, 0)).is_some());
    }

    #[test]
    fn handles_sit_outside_the_picture() {
        let image = Bitmap::new(50, 40, 0);
        let l = Layout::new(500, 400, &image, 2);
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
        let l = Layout::new(500, 400, &image, 8);
        let mut c = Canvas::new(500, 400);
        draw_picture(&mut c, &l, &image, 8, (100, 90), true);
        marquee(&mut c, &l, l.origin((100, 90)), Rect::new(-10, -10, 200, 200), 8);
        draw_part(&mut c, &l, l.origin((0, 0)), &image, (-1000, 1000), 8);
    }
}
