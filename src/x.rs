//! Windows, properties and pixel output over the X11 connection.

use crate::draw::{Canvas, Rect, FACE};
use x11rb::{
    connection::{Connection, RequestConnection},
    properties::{WmSizeHints, WmSizeHintsSpecification},
    protocol::xproto::*,
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _NET_WM_ICON,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
    }
}

#[derive(Clone, Copy)]
struct OutputFormat {
    depth: u8,
    bpp: u8,
    pad: u8,
    masks: [u32; 3],
    msb_first: bool,
}

impl OutputFormat {
    fn detect(conn: &impl Connection, screen: &Screen) -> Self {
        let setup = conn.setup();
        let depth = screen.root_depth;
        let (bpp, pad) = setup.pixmap_formats.iter()
            .find(|f| f.depth == depth)
            .map(|f| (f.bits_per_pixel, f.scanline_pad))
            .unwrap_or((32, 32));
        let masks = screen.allowed_depths.iter()
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.visual_id == screen.root_visual)
            .map(|v| [v.red_mask, v.green_mask, v.blue_mask])
            .unwrap_or([0xff0000, 0xff00, 0xff]);
        Self { depth, bpp, pad, masks, msb_first: setup.image_byte_order == ImageOrder::MSB_FIRST }
    }

    fn pixel(&self, rgb: u32) -> u32 {
        let pack = |channel: u32, mask: u32| {
            if mask == 0 {
                return 0;
            }
            ((channel >> (8 - mask.count_ones().min(8))) << mask.trailing_zeros()) & mask
        };
        pack(rgb >> 16 & 255, self.masks[0])
            | pack(rgb >> 8 & 255, self.masks[1])
            | pack(rgb & 255, self.masks[2])
    }

    fn row_bytes(&self, width: usize) -> usize {
        let pad = (self.pad as usize).max(8);
        (width * self.bpp as usize).div_ceil(pad) * pad / 8
    }

    /// Reverse of `convert_row` for a whole image; narrow channels are widened to 8 bits.
    fn decode(&self, data: &[u8], w: usize, h: usize) -> Option<Vec<u32>> {
        let bytes = self.bpp as usize / 8;
        let stride = self.row_bytes(w);
        if !(2..=4).contains(&bytes) || w == 0 || data.len() < stride * h {
            return None;
        }
        let channel = |value: u32, mask: u32| {
            let bits = mask.count_ones();
            if bits == 0 {
                return 0;
            }
            let v = (value & mask) >> mask.trailing_zeros();
            (v * 255 + ((1 << bits) - 1) / 2) / ((1 << bits) - 1)
        };
        let mut out = Vec::with_capacity(w * h);
        for row in data.chunks_exact(stride).take(h) {
            for p in row.chunks_exact(bytes).take(w) {
                let value = if self.msb_first {
                    p.iter().fold(0, |v, &b| v << 8 | u32::from(b))
                } else {
                    p.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b))
                };
                let [r, g, b] = self.masks.map(|m| channel(value, m));
                out.push(r << 16 | g << 8 | b);
            }
        }
        Some(out)
    }

    fn convert_row(&self, src: &[u32], out: &mut Vec<u8>) {
        let start = out.len();
        let bytes = (self.bpp as usize / 8).clamp(1, 4);
        // The usual screens, without working out the masks for every pixel.
        let common = match (self.bpp, self.masks, self.msb_first) {
            (16, [0xf800, 0x07e0, 0x001f], false) => {
                for &rgb in src {
                    let value = (rgb >> 8 & 0xf800) | (rgb >> 5 & 0x07e0) | (rgb >> 3 & 0x001f);
                    out.extend_from_slice(&(value as u16).to_le_bytes());
                }
                true
            }
            (32, [0xff0000, 0xff00, 0xff], false) => {
                for &rgb in src {
                    out.extend_from_slice(&(rgb & 0xffffff).to_le_bytes());
                }
                true
            }
            _ => false,
        };
        for &rgb in src.iter().filter(|_| !common) {
            let value = self.pixel(rgb);
            if self.msb_first {
                out.extend_from_slice(&value.to_be_bytes()[4 - bytes..]);
            } else {
                out.extend_from_slice(&value.to_le_bytes()[..bytes]);
            }
        }
        out.resize(start + self.row_bytes(src.len()), 0);
    }
}

/// A window with its drawing and what the server already shows of it.
pub struct Surface {
    pub win: Window,
    pub canvas: Canvas,
    shown: Option<Canvas>,
}

impl Surface {
    /// The server lost the contents, for example because another window covered them.
    pub fn expose(&mut self) {
        self.shown = None;
    }
}

pub struct X {
    pub conn: RustConnection,
    pub root: Window,
    pub screen: (i32, i32),
    pub a: Atoms,
    gc: Gcontext,
    format: OutputFormat,
    max_request: usize,
    busy: Cursor,
    /// Arrows for the right, bottom and corner resize handles.
    resize: [Cursor; 3],
    first_key: u8,
    /// Plain and shifted symbol of every key.
    keys: Vec<[u32; 2]>,
    second: Vec<[u32; 2]>,
}

impl X {
    pub fn open() -> Res<Self> {
        let (conn, n) = RustConnection::connect(None)
            .map_err(|e| format!("Cannot connect to X11 (DISPLAY): {e}"))?;
        let screen = &conn.setup().roots[n];
        let root = screen.root;
        let size = (i32::from(screen.width_in_pixels), i32::from(screen.height_in_pixels));
        let format = OutputFormat::detect(&conn, screen);
        let a = Atoms::new(&conn)?.reply()?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        // The hourglass or watch of the standard cursor font.
        let (font, busy) = (conn.generate_id()?, conn.generate_id()?);
        conn.open_font(font, b"cursor")?;
        conn.create_glyph_cursor(busy, font, font, 150, 151, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
        // Horizontal and vertical double arrows and the bottom right corner.
        let mut resize = [0; 3];
        for (cursor, glyph) in resize.iter_mut().zip([108, 116, 14]) {
            *cursor = conn.generate_id()?;
            conn.create_glyph_cursor(*cursor, font, font, glyph, glyph + 1, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
        }
        conn.close_font(font)?;
        let max_request = conn.maximum_request_bytes().min(1 << 18);
        let mut x = X {
            conn, root, screen: size, a, gc, format, max_request, busy, resize, first_key: 0, keys: Vec::new(), second: Vec::new(),
        };
        // Without this the server leaves the number of the keyboard layout out of key events.
        let _ = x11rb::protocol::xkb::ConnectionExt::xkb_use_extension(&x.conn, 1, 0)?.reply();
        x.load_keys()?;
        Ok(x)
    }

    pub fn load_keys(&mut self) -> Res<()> {
        let (min, max) = (self.conn.setup().min_keycode, self.conn.setup().max_keycode);
        let map = self.conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        self.first_key = min;
        self.keys = map
            .keysyms
            .chunks(usize::from(map.keysyms_per_keycode).max(1))
            .map(|c| [c[0], c.get(1).copied().filter(|&s| s != 0).unwrap_or(c[0])])
            .collect();
        // A second keyboard layout sits in columns 2 and 3.
        self.second = map
            .keysyms
            .chunks(usize::from(map.keysyms_per_keycode).max(1))
            .map(|c| [c.get(2).copied().unwrap_or(0), c.get(3).copied().unwrap_or(0)])
            .collect();
        Ok(())
    }

    /// What a key press writes, in the keyboard layout that is active. [`Self::symbol`] stays
    /// on the first layout, so that shortcuts keep their letters.
    pub fn typed(&self, e: &KeyPressEvent) -> String {
        let symbol = self.typed_symbol(e);
        ruztpi_bidi::keys::text(symbol).unwrap_or_else(|| character(symbol).map(String::from).unwrap_or_default())
    }

    /// The key symbol of a press in the active layout, for text boxes and file dialogs.
    pub fn typed_symbol(&self, e: &KeyPressEvent) -> u32 {
        let index = usize::from(e.detail.saturating_sub(self.first_key));
        let [plain, shifted] = self.second.get(index).copied().unwrap_or([0, 0]);
        if ruztpi_bidi::keys::group(e.state.into()) > 0 && plain != 0 {
            let shift = u16::from(e.state) & u16::from(ModMask::SHIFT) != 0;
            if shift && shifted != 0 { shifted } else { plain }
        } else {
            self.symbol(e)
        }
    }

    /// Key symbol of a key press. Keypad keys become their ordinary counterparts.
    pub fn symbol(&self, e: &KeyPressEvent) -> u32 {
        let has = |m: ModMask| u16::from(e.state) & u16::from(m) != 0;
        let index = usize::from(e.detail.saturating_sub(self.first_key));
        let [plain, shifted] = self.keys.get(index).copied().unwrap_or([0, 0]);
        let keypad = (0xff80..=0xffbf).contains(&plain);
        let shift = has(ModMask::SHIFT) != (keypad && has(ModMask::M2));
        let caps = has(ModMask::LOCK) && (0x61..=0x7a).contains(&plain);
        let symbol = if shift != caps { shifted } else { plain };
        match symbol {
            0xff8d => 0xff0d,
            0xff95 => 0xff50,
            0xff96..=0xff99 => symbol - 0xff96 + 0xff51,
            0xff9a | 0xff9b => symbol - 0xff9a + 0xff55,
            0xff9c => 0xff57,
            0xffaa..=0xffb9 => symbol - 0xff80,
            _ => symbol,
        }
    }

    /// Creates and shows a window. With a parent it is a fixed-size dialog centred on it.
    pub fn window(&self, w: i32, h: i32, title: &str, icon: &[u32], parent: Option<Window>) -> Res<Surface> {
        let win = self.conn.generate_id()?;
        let (mut px, mut py) = ((self.screen.0 - w) / 2, (self.screen.1 - h) / 2);
        let mut hints = WmSizeHints { min_size: Some((MIN_W, MIN_H)), ..Default::default() };
        if let Some(p) = parent {
            let g = self.conn.get_geometry(p)?.reply()?;
            let o = self.conn.translate_coordinates(p, self.root, 0, 0)?.reply()?;
            px = i32::from(o.dst_x) + (i32::from(g.width) - w) / 2;
            py = i32::from(o.dst_y) + (i32::from(g.height) - h) / 2;
            hints.min_size = Some((w, h));
            hints.max_size = Some((w, h));
        }
        px = px.clamp(0, (self.screen.0 - w).max(0));
        py = py.clamp(0, (self.screen.1 - h).max(0));
        hints.position = Some((WmSizeHintsSpecification::ProgramSpecified, px, py));
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT, win, self.root, px as i16, py as i16, w as u16, h as u16,
            0, WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().background_pixel(self.format.pixel(FACE)).event_mask(
                EventMask::EXPOSURE | EventMask::KEY_PRESS | EventMask::STRUCTURE_NOTIFY
                    | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW,
            ),
        )?;
        let (c, a) = (&self.conn, &self.a);
        let set32 = |p: Atom, t: AtomEnum, v: &[u32]| c.change_property32(PropMode::REPLACE, win, p, t, v);
        c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"rpaint\0Rpaint\0")?;
        set32(a.WM_PROTOCOLS, AtomEnum::ATOM, &[a.WM_DELETE_WINDOW])?;
        set32(a._NET_WM_ICON, AtomEnum::CARDINAL, icon)?;
        if let Some(p) = parent {
            set32(AtomEnum::WM_TRANSIENT_FOR.into(), AtomEnum::WINDOW, &[p])?;
            set32(a._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[a._NET_WM_WINDOW_TYPE_DIALOG])?;
        }
        hints.set_normal_hints(c, win)?;
        self.set_title(win, title)?;
        c.map_window(win)?;
        Ok(Surface { win, canvas: Canvas::new(w, h), shown: None })
    }

    pub fn set_title(&self, win: Window, title: &str) -> Res<()> {
        let c = &self.conn;
        let text = title.as_bytes();
        c.change_property8(PropMode::REPLACE, win, self.a._NET_WM_NAME, self.a.UTF8_STRING, text)?;
        c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, text)?;
        Ok(())
    }

    /// The arrow of resize handle `which`, or the ordinary pointer.
    pub fn set_resize_cursor(&self, win: Window, which: Option<usize>) -> Res<()> {
        let cursor = which.map_or(x11rb::NONE, |i| self.resize[i]);
        self.conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(cursor))?;
        Ok(())
    }

    pub fn set_busy(&self, win: Window, busy: bool) -> Res<()> {
        let cursor = if busy { self.busy } else { x11rb::NONE };
        self.conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(cursor))?;
        self.conn.flush()?;
        Ok(())
    }

    /// The whole screen as 0xRRGGBB pixels.
    pub fn capture(&self) -> Res<(usize, usize, Vec<u32>)> {
        let (w, h) = (self.screen.0 as usize, self.screen.1 as usize);
        let reply = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.root, 0, 0, w as u16, h as u16, !0)?
            .reply()?;
        let px = self.format.decode(&reply.data, w, h).ok_or("unsupported screen format")?;
        Ok((w, h, px))
    }

    /// Position and size of the active window with its frame, clipped to the screen.
    /// `None` when the window manager names no window, or it is gone.
    pub fn active_window(&self) -> Option<(i32, i32, i32, i32)> {
        let atom = |name: &[u8]| Some(self.conn.intern_atom(false, name).ok()?.reply().ok()?.atom);
        let values = |win: Window, name: &[u8], kind: AtomEnum| -> Option<Vec<u32>> {
            let reply = self.conn.get_property(false, win, atom(name)?, kind, 0, 4).ok()?.reply().ok()?;
            let found = reply.value32()?.collect();
            Some(found)
        };
        let win = *values(self.root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?.first()?;
        if win == x11rb::NONE || win == self.root {
            return None;
        }
        let size = self.conn.get_geometry(win).ok()?.reply().ok()?;
        let at = self.conn.translate_coordinates(win, self.root, 0, 0).ok()?.reply().ok()?;
        let frame = values(win, b"_NET_FRAME_EXTENTS", AtomEnum::CARDINAL)
            .filter(|v| v.len() == 4)
            .map_or([0; 4], |v| [v[0], v[1], v[2], v[3]].map(|n| n.min(256) as i32));
        let inner = (at.dst_x.into(), at.dst_y.into(), size.width.into(), size.height.into());
        framed(inner, frame, self.screen)
    }

    /// Sends the part of the drawing that the server does not show yet.
    pub fn present(&self, s: &mut Surface) -> Res<()> {
        let all = Rect::new(0, 0, s.canvas.w, s.canvas.h);
        let changed = match &s.shown {
            Some(old) => s.canvas.changed(old),
            None => Some(all),
        };
        let Some(r) = changed else { return Ok(()) };
        // A copy of the whole window is only needed when there is none of its size.
        match &s.shown {
            Some(old) if (old.w, old.h) == (s.canvas.w, s.canvas.h) => self.present_part(s, r)?,
            _ => {
                self.put(s.win, &s.canvas, r)?;
                s.shown = Some(s.canvas.clone());
            }
        }
        self.conn.flush()?;
        Ok(())
    }

    /// Sends one part that is known to have changed, without comparing the whole window.
    pub fn present_part(&self, s: &mut Surface, r: Rect) -> Res<()> {
        let Some(old) = &mut s.shown else { return self.present(s) };
        if r.w == 0 || r.h == 0 {
            return Ok(());
        }
        self.put(s.win, &s.canvas, r)?;
        for y in r.y..r.y + r.h {
            let at = (y * s.canvas.w + r.x) as usize..(y * s.canvas.w + r.x + r.w) as usize;
            old.px[at.clone()].copy_from_slice(&s.canvas.px[at]);
        }
        Ok(())
    }

    /// Sends one part of a canvas, which must lie inside it, to the same place in the window.
    pub fn put(&self, win: Window, canvas: &Canvas, r: Rect) -> Res<()> {
        let row_bytes = self.format.row_bytes(r.w as usize);
        let max_rows = ((self.max_request - 64) / row_bytes).max(1) as i32;
        let mut data = Vec::with_capacity(row_bytes * max_rows.min(r.h) as usize);
        let mut y = r.y;
        while y < r.y + r.h {
            let rows = max_rows.min(r.y + r.h - y);
            data.clear();
            for j in y..y + rows {
                let i = (j * canvas.w + r.x) as usize;
                self.format.convert_row(&canvas.px[i..i + r.w as usize], &mut data);
            }
            self.conn.put_image(
                ImageFormat::Z_PIXMAP, win, self.gc, r.w as u16, rows as u16,
                r.x as i16, y as i16, 0, self.format.depth, &data,
            )?;
            y += rows;
        }
        Ok(())
    }
}

/// The rectangle (x, y, width, height) grown by the frame (left, right, top, bottom)
/// and cut to the screen; `None` when nothing of it is on the screen.
fn framed(
    (x, y, w, h): (i32, i32, i32, i32),
    [left, right, top, bottom]: [i32; 4],
    screen: (i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let (x0, y0) = ((x - left).max(0), (y - top).max(0));
    let (x1, y1) = ((x + w + right).min(screen.0), (y + h + bottom).min(screen.1));
    (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
}

/// Smallest size of the main window: every menu fits inside it.
pub const MIN_W: i32 = 400;
pub const MIN_H: i32 = 360;

/// The character of a Latin-1 or Unicode key symbol.
fn character(symbol: u32) -> Option<char> {
    match symbol {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(symbol),
        0x0100_0100..=0x0110_ffff => char::from_u32(symbol - 0x0100_0000),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_clips_a_window() {
        let screen = (800, 600);
        assert_eq!(framed((100, 100, 200, 50), [4, 4, 22, 4], screen), Some((96, 78, 208, 76)));
        assert_eq!(framed((-50, 580, 100, 100), [0; 4], screen), Some((0, 580, 50, 20)));
        assert_eq!(framed((900, 0, 10, 10), [0; 4], screen), None);
    }

    #[test]
    fn packs_16_bit_rows_with_padding() {
        let mut format =
            OutputFormat { depth: 16, bpp: 16, pad: 32, masks: [0xf800, 0x07e0, 0x001f], msb_first: false };
        let mut out = Vec::new();
        format.convert_row(&[0xff0000, 0x00ff00, 0x0000ff], &mut out);
        assert_eq!(out, [0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0, 0]);
        assert_eq!(format.decode(&out, 3, 1).unwrap(), [0xff0000, 0x00ff00, 0x0000ff]);
        assert!(format.decode(&out, 3, 2).is_none());
        format.msb_first = true;
        out.clear();
        format.convert_row(&[0xff0000], &mut out);
        assert_eq!(out, [0xf8, 0x00, 0, 0]);
    }
}
