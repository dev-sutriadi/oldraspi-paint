//! The Open and Save As dialog, in the layout of the classic Windows file dialog.

use crate::menu::tr;
use crate::scroll::{Part, ScrollBar, BAR};
use crate::draw::{Canvas, Fonts, Rect, DARK, FACE, HILITE, LIGHT};
use crate::{files, icons};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const W: i32 = 426;
pub const H: i32 = 280;
const ROW: i32 = 16;
const PATH: Rect = Rect { x: 76, y: 10, w: 310, h: 22 };
const UP: Rect = Rect { x: 392, y: 9, w: 24, h: 24 };
const LIST: Rect = Rect { x: 10, y: 40, w: 406, h: 164 };
const NAME: Rect = Rect { x: 100, y: 214, w: 226, h: 22 };
const TYPE: Rect = Rect { x: 100, y: 244, w: 226, h: 22 };
const OK: Rect = Rect { x: 336, y: 213, w: 80, h: 24 };
const CANCEL: Rect = Rect { x: 336, y: 243, w: 80, h: 24 };
const ROWS: usize = ((LIST.h - 4) / ROW) as usize;

struct Entry {
    name: String,
    dir: bool,
}

#[derive(PartialEq, Debug)]
pub enum Outcome {
    Stay,
    Cancel,
    /// The file to open, or the name to save under.
    Choose(PathBuf),
}

pub struct FileDialog {
    pub save: bool,
    dir: PathBuf,
    entries: Vec<Entry>,
    selected: Option<usize>,
    top: usize,
    name: String,
    /// The suggested name is still untouched, so typing replaces it.
    suggested: bool,
    error: Option<&'static str>,
    held: Option<Rect>,
    /// Scroll bar part held down, and where the thumb was grabbed.
    bar: Option<(Part, i32)>,
}

impl FileDialog {
    pub fn new(dir: PathBuf, save: bool, name: &str) -> Self {
        let mut d = FileDialog {
            save,
            dir: PathBuf::from("/"),
            entries: Vec::new(),
            selected: None,
            top: 0,
            name: String::new(),
            suggested: !name.is_empty(),
            error: None,
            held: None,
            bar: None,
        };
        if !d.enter(&dir) {
            d.enter(Path::new("/"));
        }
        d.name = name.to_string();
        d
    }

    /// Lists a folder. Leaves everything as it was if the folder cannot be read.
    fn enter(&mut self, dir: &Path) -> bool {
        let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let Ok(list) = fs::read_dir(&dir) else {
            self.error = Some(tr("Folder tidak dapat dibuka", "The folder cannot be opened"));
            return false;
        };
        self.entries = list
            .flatten()
            .filter_map(|e| {
                // Names that are not UTF-8 cannot be typed or shown, but rfm can still pass them.
                let name = e.file_name().into_string().ok()?;
                let path = e.path();
                let dir = path.is_dir();
                (!name.starts_with('.') && (dir || files::supported(&path))).then_some(Entry { name, dir })
            })
            .collect();
        self.entries.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase()));
        // Coming back up selects the folder we left.
        self.selected = self
            .dir
            .strip_prefix(&dir)
            .ok()
            .and_then(|p| p.components().next())
            .and_then(|c| self.entries.iter().position(|e| c.as_os_str() == e.name.as_str()));
        self.dir = dir;
        self.top = 0;
        if !self.save {
            self.name.clear();
        }
        self.error = None;
        self.reveal();
        true
    }

    fn up(&mut self) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            self.enter(&parent);
        }
    }

    fn reveal(&mut self) {
        if let Some(i) = self.selected {
            self.top = self.top.clamp((i + 1).saturating_sub(ROWS), i);
        }
    }

    fn select(&mut self, i: usize) {
        let Some(entry) = self.entries.get(i) else { return };
        if !entry.dir {
            self.name = entry.name.clone();
        } else if !self.save {
            self.name.clear();
        }
        self.suggested = false;
        self.selected = Some(i);
        self.error = None;
        self.reveal();
    }

    fn accept(&mut self) -> Outcome {
        if let Some(i) = self.selected {
            if self.save && self.entries[i].dir {
                let dir = self.dir.join(&self.entries[i].name);
                self.selected = None;
                self.enter(&dir);
                return Outcome::Stay;
            }
        }
        let typed = self.name.trim();
        let path = match (typed, self.selected) {
            ("", Some(i)) => self.dir.join(&self.entries[i].name),
            ("", None) => return Outcome::Stay,
            _ => match (typed.strip_prefix("~/"), std::env::var_os("HOME")) {
                (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
                _ => self.dir.join(typed),
            },
        };
        if path.is_dir() {
            self.enter(&path);
        } else if path.is_file() || (self.save && !path.exists()) {
            return Outcome::Choose(path);
        } else {
            self.error = Some(tr("Berkas tidak ditemukan", "File not found"));
        }
        Outcome::Stay
    }

    pub fn key(&mut self, symbol: u32, ctrl: bool) -> Outcome {
        let last = self.entries.len().saturating_sub(1);
        let at = self.selected;
        match symbol {
            0xff1b => return Outcome::Cancel,
            0xff0d => return self.accept(),
            0xff52 => self.select(at.map_or(0, |i| i.saturating_sub(1))),
            0xff54 => self.select(at.map_or(0, |i| (i + 1).min(last))),
            0xff55 => self.select(at.map_or(0, |i| i.saturating_sub(ROWS - 1))),
            0xff56 => self.select(at.map_or(0, |i| (i + ROWS - 1).min(last))),
            0xff50 => self.select(0),
            0xff57 => self.select(last),
            0xff08 if self.name.is_empty() => self.up(),
            0xff08 => {
                self.suggested = false;
                self.name.pop();
                self.typed();
            }
            _ if ctrl => {}
            _ => {
                // Latin-1 symbols equal their character; others carry it in the low 24 bits.
                let c = match symbol {
                    0x20..=0x7e | 0xa0..=0xff => char::from_u32(symbol),
                    0x0100_0100..=0x0110_ffff => char::from_u32(symbol - 0x0100_0000),
                    _ => None,
                };
                if let Some(c) = c {
                    if std::mem::take(&mut self.suggested) {
                        self.name.clear();
                    }
                    self.name.push(c);
                    self.typed();
                }
            }
        }
        Outcome::Stay
    }

    /// After typing, selects the first entry that starts with the name.
    fn typed(&mut self) {
        self.error = None;
        if self.save {
            self.selected = None;
            return;
        }
        let name = self.name.to_lowercase();
        self.selected = self
            .entries
            .iter()
            .position(|e| !name.is_empty() && e.name.to_lowercase().starts_with(&name));
        self.reveal();
    }

    fn scroll_bar(&self) -> Option<ScrollBar> {
        (self.entries.len() > ROWS).then(|| ScrollBar {
            rect: Rect::new(LIST.x + LIST.w - 2 - BAR, LIST.y + 2, BAR, LIST.h - 4),
            vertical: true,
            total: self.entries.len() as i32,
            page: ROWS as i32,
            pos: self.top as i32,
        })
    }

    pub fn press(&mut self, x: i32, y: i32, double: bool) -> Outcome {
        self.held = [UP, OK, CANCEL].into_iter().find(|r| r.contains(x, y));
        if let Some((bar, part)) = self.scroll_bar().and_then(|b| b.hit(x, y).map(|p| (b, p))) {
            self.bar = Some((part, bar.grab(x, y)));
            self.top = bar.stepped(part, 1) as usize;
        } else if LIST.contains(x, y) {
            let i = self.top + ((y - LIST.y - 2).max(0) / ROW) as usize;
            if i < self.entries.len() {
                self.select(i);
                if double {
                    return self.accept();
                }
            }
        }
        Outcome::Stay
    }

    pub fn motion(&mut self, x: i32, y: i32) {
        if let (Some((Part::Thumb, grab)), Some(bar)) = (self.bar, self.scroll_bar()) {
            self.top = bar.dragged(x, y, grab) as usize;
        }
    }

    pub fn release(&mut self, x: i32, y: i32) -> Outcome {
        self.bar = None;
        match self.held.take().filter(|r| r.contains(x, y)) {
            Some(UP) => self.up(),
            Some(OK) => return self.accept(),
            Some(CANCEL) => return Outcome::Cancel,
            _ => {}
        }
        Outcome::Stay
    }

    /// Repeats a held scroll bar arrow. Returns whether something is held.
    pub fn repeat(&mut self) -> bool {
        match (self.bar, self.scroll_bar()) {
            (Some((part, _)), Some(bar)) if part != Part::Thumb => {
                self.top = bar.stepped(part, 1) as usize;
                true
            }
            _ => false,
        }
    }

    pub fn wheel(&mut self, down: bool) {
        let max = self.entries.len().saturating_sub(ROWS);
        self.top = if down { (self.top + 3).min(max) } else { self.top.saturating_sub(3) };
    }

    pub fn draw(&self, c: &mut Canvas, f: &mut Fonts) {
        c.fill(Rect::new(0, 0, c.w, c.h), FACE);
        f.text(c, 10, PATH.y + 4, tr("Folder:", "Folder:"), DARK);
        c.field(PATH, LIGHT);
        // The end of a long path says more than its start.
        let mut path = self.dir.to_string_lossy().into_owned();
        while f.width(&path) > PATH.w - 12 {
            path = format!("...{}", path.trim_start_matches("...").chars().skip(1).collect::<String>());
        }
        f.text(c, PATH.x + 6, PATH.y + 4, &path, DARK);
        self.button(c, f, UP, "");
        let push = i32::from(self.held == Some(UP));
        for i in 0..5 {
            c.fill(Rect::new(UP.x + 11 - i + push, UP.y + 6 + i + push, 1 + 2 * i, 1), DARK);
        }
        c.fill(Rect::new(UP.x + 10 + push, UP.y + 11 + push, 3, 6), DARK);

        c.field(LIST, LIGHT);
        let bar = self.scroll_bar();
        let width = LIST.w - 4 - if bar.is_some() { BAR } else { 0 };
        for (row, entry) in self.entries.iter().enumerate().skip(self.top).take(ROWS) {
            let y = LIST.y + 2 + (row - self.top) as i32 * ROW;
            let art: &[&str] = if entry.dir { &icons::FOLDER } else { &icons::APP };
            c.art(LIST.x + 5, y + if entry.dir { 3 } else { 0 }, art, icons::color);
            let name = f.fit(&entry.name, width - 32);
            let on = self.selected == Some(row);
            if on {
                let r = Rect::new(LIST.x + 23, y, f.width(&name) + 6, ROW);
                c.fill(r, HILITE);
                c.focus(r, 0xffff00);
            }
            f.text(c, LIST.x + 26, y + 1, &name, if on { LIGHT } else { DARK });
        }
        if let Some(bar) = bar {
            bar.draw(c, self.bar.map(|b| b.0));
        }

        f.text(c, 10, NAME.y + 4, tr("Nama berkas:", "File name:"), DARK);
        c.field(NAME, LIGHT);
        let mut name = self.name.clone();
        while f.width(&name) > NAME.w - 14 {
            name.remove(0);
        }
        f.text(c, NAME.x + 6, NAME.y + 4, &name, DARK);
        c.fill(Rect::new(NAME.x + 6 + f.width(&name), NAME.y + 4, 1, 14), DARK);
        if let Some(error) = self.error {
            f.text(c, 10, TYPE.y + 4, error, 0x800000);
        } else {
            f.text(c, 10, TYPE.y + 4, tr("Jenis berkas:", "File type:"), DARK);
            c.sunken(TYPE);
            f.text(c, TYPE.x + 6, TYPE.y + 4, if self.save { "PNG, BMP, JPEG" } else { "PNG, BMP, JPEG, GIF" }, DARK);
        }
        self.button(c, f, OK, if self.save { tr("Simpan", "Save") } else { tr("Buka", "Open") });
        self.button(c, f, CANCEL, tr("Batal", "Cancel"));
    }

    fn button(&self, c: &mut Canvas, f: &mut Fonts, r: Rect, text: &str) {
        button(c, f, r, text, self.held == Some(r));
    }
}

pub fn button(c: &mut Canvas, f: &mut Fonts, r: Rect, text: &str, down: bool) {
    c.fill(r, FACE);
    if down { c.pressed(r) } else { c.raised(r) }
    let push = i32::from(down);
    let x = r.x + (r.w - f.width(text)) / 2 + push;
    f.text(c, x, r.y + (r.h - 14) / 2 + push, text, DARK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_mode_accepts_a_new_name() {
        let root = std::env::temp_dir().join(format!("rpaint-dialog-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("abc.png"), b"").unwrap();
        let root = fs::canonicalize(root).unwrap();
        let mut d = FileDialog::new(root.clone(), true, "");
        d.key(u32::from(b'a'), false);
        assert_eq!(d.key(0xff0d, false), Outcome::Choose(root.join("a")));
        let mut d = FileDialog::new(root.clone(), false, "");
        d.key(u32::from(b'a'), false);
        assert_eq!(d.key(0xff0d, false), Outcome::Stay);
        let mut d = FileDialog::new(root.clone(), true, "gambar.png");
        d.key(u32::from(b'z'), false);
        assert_eq!(d.key(0xff0d, false), Outcome::Choose(root.join("z")));
        fs::create_dir(root.join("sub")).unwrap();
        let mut d = FileDialog::new(root.clone(), true, "x.png");
        d.key(0xff54, false);
        assert_eq!(d.key(0xff0d, false), Outcome::Stay);
        assert_eq!(d.key(0xff0d, false), Outcome::Choose(root.join("sub/x.png")));
        fs::remove_dir_all(root).unwrap();
    }
}
