//! Menu bar and drop-down menus in classic Windows style, shared origin with rpv.

use crate::draw::{Canvas, Fonts, Rect, DARK, FACE, HILITE, LIGHT, LINE_H, SHADOW};
use std::sync::OnceLock;

/// Picks the interface language: Indonesian unless the locale is English, as in rcontrol.
pub fn tr(id: &'static str, en: &'static str) -> &'static str {
    static EN: OnceLock<bool> = OnceLock::new();
    let english = *EN.get_or_init(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .is_some_and(|v| v.starts_with("en"))
    });
    if english { en } else { id }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    New, Open, Save, SaveAs, Shot, ShotDelayed, Exit,
    Undo, Redo, Cut, Copy, Paste, Delete, SelectAll,
    ZoomIn, ZoomOut, Actual, Grid,
    FlipH, FlipV, Rotate, Invert, Size, Crop, Clear,
    About,
}

/// What the commands need to know to look enabled or checked.
#[derive(Clone, Copy, Default)]
pub struct State {
    pub undo: bool,
    pub redo: bool,
    pub selection: bool,
    pub clipboard: bool,
    pub grid: bool,
}

impl State {
    pub fn enabled(&self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Undo => self.undo,
            Cmd::Redo => self.redo,
            Cmd::Cut | Cmd::Copy | Cmd::Delete | Cmd::Crop => self.selection,
            Cmd::Paste => self.clipboard,
            _ => true,
        }
    }

    fn checked(&self, cmd: Cmd) -> bool {
        cmd == Cmd::Grid && self.grid
    }
}

/// Command, Indonesian and English label with `&` before the access key, and shortcut.
type Item = Option<(Cmd, &'static str, &'static str, &'static str)>;

const MENUS: [(&str, &str, &[Item]); 5] = [
    ("&Berkas", "&File", &[
        Some((Cmd::New, "&Baru...", "&New...", "Ctrl+N")),
        Some((Cmd::Open, "Bu&ka...", "&Open...", "Ctrl+O")),
        Some((Cmd::Save, "&Simpan", "&Save", "Ctrl+S")),
        Some((Cmd::SaveAs, "Simpan sebag&ai...", "Save &as...", "")),
        None,
        Some((Cmd::Shot, "Ambil s&creenshot", "Take s&creenshot", "Print Scr")),
        Some((Cmd::ShotDelayed, "Screenshot &tunda 5 detik", "Screenshot after 5 secon&ds", "")),
        None,
        Some((Cmd::Exit, "Kelua&r", "E&xit", "Ctrl+Q")),
    ]),
    ("&Sunting", "&Edit", &[
        Some((Cmd::Undo, "&Urungkan", "&Undo", "Ctrl+Z")),
        Some((Cmd::Redo, "U&langi", "&Redo", "Ctrl+Y")),
        None,
        Some((Cmd::Cut, "Po&tong", "Cu&t", "Ctrl+X")),
        Some((Cmd::Copy, "&Salin", "&Copy", "Ctrl+C")),
        Some((Cmd::Paste, "Tem&pel", "&Paste", "Ctrl+V")),
        Some((Cmd::Delete, "&Hapus pilihan", "&Delete selection", "Del")),
        Some((Cmd::SelectAll, "Pilih s&emua", "Select &all", "Ctrl+A")),
    ]),
    ("&Tampilan", "&View", &[
        Some((Cmd::ZoomIn, "Per&besar", "Zoom &in", "+")),
        Some((Cmd::ZoomOut, "Per&kecil", "Zoom &out", "-")),
        Some((Cmd::Actual, "&Ukuran asli", "&Actual size", "Ctrl+1")),
        None,
        Some((Cmd::Grid, "&Garis piksel", "Pixel &grid", "Ctrl+G")),
    ]),
    ("&Gambar", "&Image", &[
        Some((Cmd::FlipH, "Balik &mendatar", "Flip &horizontal", "")),
        Some((Cmd::FlipV, "Balik &tegak", "Flip &vertical", "")),
        Some((Cmd::Rotate, "&Putar 90 derajat", "&Rotate 90 degrees", "Ctrl+R")),
        Some((Cmd::Invert, "Balik &warna", "&Invert colors", "Ctrl+I")),
        None,
        Some((Cmd::Size, "&Ukuran kanvas...", "Canvas &size...", "Ctrl+E")),
        Some((Cmd::Crop, "Pang&kas ke pilihan", "&Crop to selection", "")),
        Some((Cmd::Clear, "&Bersihkan", "C&lear", "")),
    ]),
    ("Ba&ntuan", "&Help", &[
        Some((Cmd::About, "&Tentang rpaint...", "&About rpaint...", "")),
    ]),
];

pub const MENU_H: i32 = 19;
const ITEM_H: i32 = 18;
const RULE_H: i32 = 8;

/// Splits a label into its text and the character position of the access key.
fn label(text: &str) -> (String, Option<usize>) {
    (text.replacen('&', "", 1), text.chars().position(|c| c == '&'))
}

fn access_key(text: &str) -> Option<char> {
    let (plain, at) = label(text);
    plain.chars().nth(at?).map(|c| c.to_ascii_lowercase())
}

/// Text with its access key underlined.
fn draw_label(c: &mut Canvas, f: &mut Fonts, x: i32, y: i32, text: &str, color: u32) {
    let (plain, at) = label(text);
    f.text(c, x, y, &plain, color);
    if let Some(at) = at {
        let before: String = plain.chars().take(at).collect();
        let key: String = plain.chars().skip(at).take(1).collect();
        let (left, width) = (f.width(&before), f.width(&key));
        c.fill(Rect::new(x + left, y + 13, width, 1), color);
    }
}

/// Result of input on the menus.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit { Outside, Used, Run(Cmd) }

#[derive(Default)]
pub struct Menu {
    /// Open menu.
    pub open: Option<usize>,
    /// Highlighted item of the open menu.
    item: Option<usize>,
    /// Horizontal extent of the menu titles.
    titles: Vec<(i32, i32)>,
}

impl Menu {
    pub fn new(f: &mut Fonts) -> Self {
        let mut x = 2;
        let titles = MENUS
            .iter()
            .map(|m| {
                let start = x;
                x += f.width(&label(tr(m.0, m.1)).0) + 14;
                (start, x)
            })
            .collect();
        Menu { titles, ..Default::default() }
    }

    fn title_at(&self, x: i32, y: i32) -> Option<usize> {
        self.titles.iter().position(|t| (0..MENU_H).contains(&y) && x >= t.0 && x < t.1)
    }

    /// Rectangle of the open menu and of each of its items.
    fn drop_down(&self, f: &mut Fonts, w: i32) -> Option<(Rect, Vec<Rect>)> {
        let menu = self.open?;
        let (mut names, mut keys, mut h) = (0, 0, 3);
        for item in MENUS[menu].2 {
            if let Some((_, id, en, key)) = item {
                names = names.max(f.width(&label(tr(id, en)).0));
                keys = keys.max(f.width(key));
            }
            h += if item.is_some() { ITEM_H } else { RULE_H };
        }
        let width = 24 + names + 24 + keys + 12;
        let r = Rect::new(self.titles[menu].0.min(w - width).max(0), MENU_H, width, h + 3);
        let mut y = r.y + 3;
        let rows = MENUS[menu].2.iter().map(|item| {
            let h = if item.is_some() { ITEM_H } else { RULE_H };
            y += h;
            Rect::new(r.x + 3, y - h, width - 6, h)
        });
        Some((r, rows.collect()))
    }

    fn open_menu(&mut self, menu: usize, first: bool) {
        self.open = Some(menu);
        self.item = first.then_some(0);
    }

    pub fn close(&mut self) {
        self.open = None;
        self.item = None;
    }

    fn run(&mut self, s: &State, cmd: Cmd) -> Hit {
        if !s.enabled(cmd) {
            return Hit::Used;
        }
        self.close();
        Hit::Run(cmd)
    }

    fn command(&self, item: usize) -> Option<Cmd> {
        MENUS[self.open?].2.get(item).copied().flatten().map(|i| i.0)
    }

    fn item_at(&self, f: &mut Fonts, w: i32, x: i32, y: i32) -> (bool, Option<usize>) {
        let Some((r, rows)) = self.drop_down(f, w) else { return (false, None) };
        let item = rows.iter().position(|r| r.contains(x, y)).filter(|&i| self.command(i).is_some());
        (r.contains(x, y), item)
    }

    pub fn press(&mut self, f: &mut Fonts, w: i32, x: i32, y: i32) -> Hit {
        if let Some(menu) = self.title_at(x, y) {
            if self.open == Some(menu) { self.close() } else { self.open_menu(menu, false) }
            return Hit::Used;
        }
        if self.open.is_some() {
            let (inside, item) = self.item_at(f, w, x, y);
            if inside { self.item = item } else { self.close() }
            return Hit::Used;
        }
        if y < MENU_H { Hit::Used } else { Hit::Outside }
    }

    pub fn release(&mut self, f: &mut Fonts, s: &State, w: i32, x: i32, y: i32) -> Hit {
        // Works both for click-click and for press-drag-release.
        match self.item_at(f, w, x, y).1.and_then(|i| self.command(i)) {
            Some(cmd) => self.run(s, cmd),
            None if self.open.is_some() => Hit::Used,
            None => Hit::Outside,
        }
    }

    pub fn motion(&mut self, f: &mut Fonts, w: i32, x: i32, y: i32) {
        if self.open.is_none() {
            return;
        }
        match self.title_at(x, y) {
            Some(menu) if self.open != Some(menu) => self.open_menu(menu, false),
            Some(_) => {}
            None => {
                let (inside, item) = self.item_at(f, w, x, y);
                if inside || item.is_some() {
                    self.item = item;
                }
            }
        }
    }

    /// Handles a key when a menu is open, or Alt+letter and F10 that open one.
    pub fn key(&mut self, s: &State, symbol: u32, alt: bool) -> Hit {
        let letter = char::from_u32(symbol).filter(char::is_ascii_graphic).map(|c| c.to_ascii_lowercase());
        let Some(menu) = self.open else {
            let titles = MENUS.iter().position(|m| alt && letter.is_some() && access_key(tr(m.0, m.1)) == letter);
            return match (symbol, titles) {
                (0xffc7, _) => { self.open_menu(0, true); Hit::Used }
                (_, Some(menu)) => { self.open_menu(menu, true); Hit::Used }
                _ => Hit::Outside,
            };
        };
        let items = MENUS[menu].2;
        let n = items.len();
        match symbol {
            0xff1b | 0xffc7 => self.close(),
            0xff51 => self.open_menu((menu + MENUS.len() - 1) % MENUS.len(), true),
            0xff53 => self.open_menu((menu + 1) % MENUS.len(), true),
            0xff52 | 0xff54 => {
                let step = if symbol == 0xff54 { 1 } else { n - 1 };
                let mut at = self.item.unwrap_or(if step == 1 { n - 1 } else { 0 });
                loop {
                    at = (at + step) % n;
                    if items[at].is_some() {
                        break;
                    }
                }
                self.item = Some(at);
            }
            0xff0d => {
                if let Some(cmd) = self.item.and_then(|i| self.command(i)) {
                    return self.run(s, cmd);
                }
            }
            _ => {
                let found = items.iter().flatten().find(|i| letter.is_some() && access_key(tr(i.1, i.2)) == letter);
                if let Some(item) = found {
                    return self.run(s, item.0);
                }
            }
        }
        Hit::Used
    }

    pub fn draw_bar(&self, c: &mut Canvas, f: &mut Fonts) {
        c.fill(Rect::new(0, 0, c.w, MENU_H), FACE);
        for (i, (menu, &(x0, x1))) in MENUS.iter().zip(&self.titles).enumerate() {
            let on = self.open == Some(i);
            if on {
                c.fill(Rect::new(x0, 1, x1 - x0, MENU_H - 2), HILITE);
            }
            draw_label(c, f, x0 + 7, 2, tr(menu.0, menu.1), if on { LIGHT } else { DARK });
        }
    }

    pub fn draw_drop_down(&self, c: &mut Canvas, f: &mut Fonts, s: &State) {
        let (Some(menu), Some((r, rows))) = (self.open, self.drop_down(f, c.w)) else { return };
        c.fill(r, FACE);
        c.raised(r);
        for (i, (item, row)) in MENUS[menu].2.iter().zip(rows).enumerate() {
            let Some((cmd, id, en, key)) = *item else {
                c.rule(row.x, row.y + RULE_H / 2 - 1, row.w);
                continue;
            };
            let on = self.item == Some(i);
            if on {
                c.fill(row, HILITE);
            }
            let text = tr(id, en);
            let y = row.y + (ITEM_H - LINE_H) / 2;
            let key_x = row.x + row.w - 9 - f.width(key);
            let mut line = |c: &mut Canvas, d: i32, ink: u32| {
                draw_label(c, f, row.x + 21 + d, y + d, text, ink);
                f.text(c, key_x + d, y + d, key, ink);
                if s.checked(cmd) {
                    c.art(row.x + 6 + d, row.y + 5 + d, &crate::icons::CHECK, |b| (b == b'#').then_some(ink));
                }
            };
            match (s.enabled(cmd), on) {
                (true, true) => line(c, 0, LIGHT),
                (true, false) => line(c, 0, DARK),
                (false, true) => line(c, 0, SHADOW),
                (false, false) => {
                    line(c, 1, LIGHT);
                    line(c, 0, SHADOW);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_keys_are_unique() {
        let unique = |labels: Vec<&str>| {
            let mut keys: Vec<_> = labels.iter().map(|l| access_key(l).expect(l)).collect();
            let n = keys.len();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), n, "{labels:?}");
        };
        unique(MENUS.iter().map(|m| m.0).collect());
        unique(MENUS.iter().map(|m| m.1).collect());
        for menu in MENUS {
            unique(menu.2.iter().flatten().map(|i| i.1).collect());
            unique(menu.2.iter().flatten().map(|i| i.2).collect());
        }
    }

    #[test]
    fn menus_fit_in_the_smallest_window() {
        let mut f = Fonts::load();
        let mut menu = Menu::new(&mut f);
        for i in 0..MENUS.len() {
            menu.open_menu(i, true);
            let (r, _) = menu.drop_down(&mut f, crate::x::MIN_W).unwrap();
            assert!(r.x + r.w <= crate::x::MIN_W && r.y + r.h <= crate::x::MIN_H, "{r:?}");
        }
    }
}
