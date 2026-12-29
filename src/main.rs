mod area;
mod doc;
mod draw;
mod files;
mod icons;
mod menu;
mod pen;
mod ruztpi;
mod scroll;
mod view;
mod x;

use ruztpi_dialog::{Answer, ColorDialog, ColorOutcome, FileDialog, FileIcon, MessageBox, Outcome};
use doc::{intersect, shape_parts, span, Bitmap, Shape, Fill, History, MAX_SIDE};
use draw::{button, Canvas, Fonts, Rect, DARK, FACE, LIGHT};
use menu::{tr, Cmd, Hit, Menu, State};
use scroll::{Part, ScrollBar};
use std::{
    env,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use view::{Handle, Layout, Spot, PALETTE, SIZES, TEXT_SIZES, ACTUAL, ZOOMS};
use x::{Res, Surface, X};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, Event},
};

/// Time for the window, or the menu that started us, to leave the screen.
const SHOT_PAUSE: Duration = Duration::from_millis(700);
const SHOT_DELAY: Duration = Duration::from_secs(5);
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_INTERVAL: Duration = Duration::from_millis(60);
const TICK: Duration = Duration::from_millis(10);
const DOUBLE_CLICK: u32 = 400;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select, Eraser, Fill, Picker, Zoom, Pencil, Brush, Text, Line, Rectangle, Ellipse,
}

impl Tool {
    /// Whether dragging it over the picture paints.
    fn draws(self) -> bool {
        matches!(self, Tool::Pencil | Tool::Brush | Tool::Eraser | Tool::Line | Tool::Rectangle | Tool::Ellipse)
    }

    pub const ALL: [Tool; 11] = [
        Tool::Select, Tool::Eraser, Tool::Fill, Tool::Picker, Tool::Zoom, Tool::Pencil, Tool::Brush,
        Tool::Text, Tool::Line, Tool::Rectangle, Tool::Ellipse,
    ];

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => tr("Pilih area (S); seret di dalamnya untuk memindahkan", "Select (S); drag inside to move"),
            Tool::Eraser => tr("Penghapus (E), memakai warna latar", "Eraser (E), paints the background colour"),
            Tool::Fill => tr("Isi warna (F)", "Fill with colour (F)"),
            Tool::Picker => tr("Ambil warna dari gambar (K)", "Pick a colour (K)"),
            Tool::Zoom => tr("Perbesar (Z): klik kiri membesar, kanan mengecil", "Zoom (Z): left in, right out"),
            Tool::Pencil => tr("Pensil 1 piksel (P)", "1 pixel pencil (P)"),
            Tool::Brush => tr("Kuas (B)", "Brush (B)"),
            Tool::Text => tr("Teks (T): klik, ketik, lalu Enter", "Text (T): click, type, then Enter"),
            Tool::Line => tr("Garis (L); Shift untuk 45 derajat", "Line (L); Shift for 45 degrees"),
            Tool::Rectangle => tr("Kotak (R); Shift untuk bujur sangkar", "Rectangle (R); Shift for a square"),
            Tool::Ellipse => tr("Elips (O); Shift untuk lingkaran", "Ellipse (O); Shift for a circle"),
        }
    }

    fn key(symbol: u32) -> Option<Tool> {
        "sefkzpbtlro"
            .chars()
            .position(|c| u32::from(c) == symbol || u32::from(c.to_ascii_uppercase()) == symbol)
            .map(|i| Tool::ALL[i])
    }
}

/// What of the main window has to be drawn again. Everything else stays as it is.
#[derive(Clone, PartialEq, Debug)]
struct Stale {
    all: bool,
    /// The tools with their choices, and the colours.
    panels: bool,
    /// The status bar.
    status: bool,
    /// Picture pixels painted by a stroke or a shape.
    ink: Vec<Rect>,
}

impl Stale {
    const NOTHING: Stale = Stale { all: false, panels: false, status: false, ink: Vec::new() };
    const ALL: Stale = Stale { all: true, panels: false, status: false, ink: Vec::new() };

    fn paint(&mut self, r: Rect) {
        // Boxes that lie close together are drawn as one.
        if let Some(last) = self.ink.last_mut() {
            let joined = union(*last, r);
            if joined.w * joined.h <= last.w * last.h + r.w * r.h {
                *last = joined;
                return;
            }
        }
        self.ink.push(r);
    }
}

/// What the pointer is doing between press and release.
enum Drag {
    /// Pencil, brush or eraser; the last point painted.
    Stroke { last: (i32, i32), color: u32, width: i32 },
    /// Line, rectangle or ellipse being sized; `to` is where the preview on the picture ends.
    Shape { from: (i32, i32), fg: u32, bg: u32, to: Option<(i32, i32)> },
    Select { from: (i32, i32) },
    /// The floating selection follows; distance from its corner.
    Move { offset: (i32, i32) },
    Bar { vertical: bool, part: Part, offset: i32 },
    Button,
    /// A resize handle: how far the pointer is from the edge it moves, and the size so far.
    Resize { handle: Handle, grab: (i32, i32), size: (i32, i32) },
}

/// A part of the picture lifted off, not yet put back.
pub struct Floating {
    pub image: Bitmap,
    pub x: i32,
    pub y: i32,
}

pub struct Typing {
    pub x: i32,
    pub y: i32,
    pub text: String,
}

/// Action waiting for the answer about unsaved changes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Next { New, Open, Shot(Duration), Exit }

enum Dialog {
    File(Box<FileDialog>),
    /// A one-line question: title, the typed text, and what it is for.
    Prompt { kind: Ask, text: String, error: bool },
    /// Unsaved changes before `Next`.
    Unsaved(Next, Box<MessageBox>),
    Message(Box<MessageBox>),
    /// Changing a square of the palette.
    Color(usize, Box<ColorDialog>),
}

#[derive(Clone, Copy, PartialEq)]
enum Ask { New, Size }

const SMALL: (i32, i32) = (340, 130);
const BUTTONS: [Rect; 2] = [
    Rect { x: 40, y: 92, w: 80, h: 24 },
    Rect { x: 130, y: 92, w: 80, h: 24 },
];
const FIELD: Rect = Rect { x: 16, y: 46, w: 308, h: 22 };

struct App {
    x: X,
    fonts: Fonts,
    main: Surface,
    menu: Menu,
    image: Bitmap,
    history: History,
    /// The picture before the operation in progress.
    before: Option<Bitmap>,
    path: Option<PathBuf>,
    modified: bool,
    tool: Tool,
    /// Tool to return to after picking a colour or zooming.
    previous: Tool,
    fg: u32,
    bg: u32,
    palette: [u32; 28],
    /// Chosen entry of `SIZES` per tool kind: brush, eraser, shapes.
    sizes: [usize; 3],
    fill: Fill,
    text_size: usize,
    zoom: usize,
    grid: bool,
    scroll: (i32, i32),
    selection: Option<Rect>,
    floating: Option<Floating>,
    clipboard: Option<Bitmap>,
    typing: Option<Typing>,
    pointer: Option<(i32, i32)>,
    /// The handle whose arrow the window shows.
    arrow: Option<Handle>,
    drag: Option<Drag>,
    repeat_at: Option<Instant>,
    click: (u32, i32, i32),
    dialog: Option<(Surface, Dialog)>,
    held: Option<usize>,
    /// What to do once the file asked for has been saved.
    pending: Option<Next>,
    /// When the unsaved picture was captured from the screen: its suggested file name.
    captured: Option<String>,
    /// Pressure of a drawing tablet's pen, for the brush and the eraser.
    pen: pen::Pen,
    /// What the window needs to show the latest events.
    stale: Stale,
    running: bool,
}

impl App {
    fn new(x: X, image: Bitmap, path: Option<PathBuf>, modified: bool) -> Res<Self> {
        let mut fonts = Fonts::load();
        let limit = ((x.screen.0 - 20).max(x::MIN_W), (x.screen.1 - 60).max(x::MIN_H));
        let need = view::window_for(&image);
        let size = (need.0.clamp(640.min(limit.0), limit.0), need.1.clamp(480.min(limit.1), limit.1));
        let main = x.window(size.0, size.1, "Ruztpi Paint", &icons::app_icon(), None)?;
        let menu = Menu::new(&mut fonts);
        let pen = pen::Pen::open(&x, main.win);
        // With a pen at hand, start with a brush wide enough to show its pressure.
        let (tool, brush) = if pen.connected() { (Tool::Brush, SIZES.len() - 1) } else { (Tool::Pencil, 2) };
        let mut app = App {
            x, fonts, main, menu, image,
            history: History::default(),
            before: None,
            path, modified,
            tool,
            previous: tool,
            fg: 0x000000,
            bg: 0xffffff,
            palette: PALETTE,
            sizes: [brush, 2, 0],
            fill: Fill::Outline,
            text_size: 1,
            zoom: ACTUAL,
            grid: false,
            scroll: (0, 0),
            selection: None,
            floating: None,
            clipboard: None,
            typing: None,
            pointer: None,
            arrow: None,
            drag: None,
            repeat_at: None,
            click: (0, 0, 0),
            dialog: None,
            held: None,
            pending: None,
            captured: None,
            pen,
            stale: Stale::ALL,
            running: true,
        };
        app.title()?;
        app.clamp_scroll();
        Ok(app)
    }

    fn name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or_else(
            || tr("tanpa nama", "untitled").to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    fn title(&mut self) -> Res<()> {
        let star = if self.modified { "*" } else { "" };
        let title = format!("{star}{} - Ruztpi Paint", self.name());
        self.x.set_title(self.main.win, &title)
    }

    fn state(&self) -> State {
        State {
            undo: self.history.can_undo() || self.floating.is_some(),
            redo: self.history.can_redo(),
            selection: self.selection.is_some() || self.floating.is_some(),
            clipboard: self.clipboard.is_some(),
            grid: self.grid,
        }
    }

    fn scale(&self) -> i32 {
        ZOOMS[self.zoom]
    }

    fn layout(&self) -> Layout {
        Layout::new(self.main.canvas.w, self.main.canvas.h, &self.image, self.scale())
    }

    fn clamp_scroll(&mut self) {
        let l = self.layout();
        self.scroll.0 = self.scroll.0.clamp(0, (l.content.0 - l.view.w).max(0));
        self.scroll.1 = self.scroll.1.clamp(0, (l.content.1 - l.view.h).max(0));
    }

    fn scroll_bar(&self, vertical: bool) -> Option<ScrollBar> {
        self.layout().scroll_bar(vertical, self.scroll)
    }

    /// Picture pixel under a window position, possibly outside the picture.
    fn pixel_at(&self, x: i32, y: i32) -> (i32, i32) {
        let o = self.layout().origin(self.scroll);
        (view::pixel(x - o.0, self.scale()), view::pixel(y - o.1, self.scale()))
    }

    /// Changes the zoom and keeps the picture point under `at` (window position) still.
    fn set_zoom(&mut self, zoom: usize, at: Option<(i32, i32)>) {
        let view = self.layout().view;
        let (x, y) = at.unwrap_or((view.x + view.w / 2, view.y + view.h / 2));
        let before = self.layout().origin(self.scroll);
        let old = self.scale();
        self.zoom = zoom.min(ZOOMS.len() - 1);
        let new = self.scale();
        // Distance from the picture corner, in the new scale.
        let (dx, dy) = ((x - before.0) * new / old, (y - before.1) * new / old);
        self.scroll = (dx - (x - view.x - view::MARGIN), dy - (y - view.y - view::MARGIN));
        self.clamp_scroll();
    }

    /// Remembers the picture before a change.
    fn begin(&mut self) {
        if self.before.is_none() {
            self.before = Some(self.image.clone());
        }
    }

    /// Ends the change started by `begin`.
    fn commit(&mut self) -> Res<()> {
        if let Some(before) = self.before.take() {
            if self.history.record(&before, &self.image) {
                self.modified = true;
                self.title()?;
            }
        }
        self.clamp_scroll();
        Ok(())
    }

    /// Puts floating pixels and typed text into the picture.
    fn settle(&mut self) -> Res<()> {
        if let Some(t) = self.typing.take() {
            if !t.text.is_empty() {
                self.begin();
                let size = TEXT_SIZES[self.text_size];
                let x = self.fonts.stamp_left(&t.text, size, t.x);
                self.fonts.stamp(&mut self.image, x, t.y, &t.text, size, self.fg);
            }
        }
        if let Some(f) = self.floating.take() {
            self.begin();
            self.image.paste(&f.image, f.x, f.y);
        }
        self.drag = None;
        self.selection = None;
        self.commit()
    }

    fn choose(&mut self, tool: Tool) -> Res<()> {
        if tool != self.tool {
            self.settle()?;
            if !matches!(self.tool, Tool::Picker | Tool::Zoom) {
                self.previous = self.tool;
            }
            self.tool = tool;
        }
        Ok(())
    }

    /// Lifts the selected pixels so that they can be moved.
    fn lift(&mut self) {
        if let (None, Some(r)) = (&self.floating, self.selection) {
            let r = intersect(r, self.image.rect());
            if r.w == 0 || r.h == 0 {
                return;
            }
            self.begin();
            let image = self.image.crop(r);
            self.image.fill_rect(r, self.bg);
            self.floating = Some(Floating { image, x: r.x, y: r.y });
        }
    }

    fn selected(&self) -> Option<Bitmap> {
        match (&self.floating, self.selection) {
            (Some(f), _) => Some(f.image.clone()),
            (None, Some(r)) => {
                let r = intersect(r, self.image.rect());
                (r.w > 0 && r.h > 0).then(|| self.image.crop(r))
            }
            _ => None,
        }
    }

    fn delete_selection(&mut self) -> Res<()> {
        if self.floating.take().is_none() {
            if let Some(r) = self.selection {
                self.begin();
                self.image.fill_rect(r, self.bg);
            }
        }
        self.selection = None;
        self.drag = None;
        self.commit()
    }

    fn paste(&mut self) -> Res<()> {
        let Some(image) = self.clipboard.clone() else { return Ok(()) };
        self.choose(Tool::Select)?;
        self.settle()?;
        // At the top left of what is visible.
        let view = self.layout().view;
        let at = self.pixel_at(view.x + view::MARGIN, view.y + view::MARGIN);
        let (x, y) = (at.0.max(0), at.1.max(0));
        self.begin();
        // A larger clipboard grows the canvas, as Paint does.
        let (w, h) = (self.image.w.max(image.w), self.image.h.max(image.h));
        if (w, h) != (self.image.w, self.image.h) {
            self.image = self.image.resized(w, h, self.bg);
        }
        let (x, y) = (x.min(w - image.w).max(0), y.min(h - image.h).max(0));
        self.selection = Some(Rect::new(x, y, image.w, image.h));
        self.floating = Some(Floating { image, x, y });
        Ok(())
    }

    /// Replaces the whole picture, as one step that can be undone.
    fn transform(&mut self, change: impl FnOnce(&mut Bitmap)) -> Res<()> {
        self.settle()?;
        self.begin();
        change(&mut self.image);
        self.commit()
    }

    fn replace(&mut self, image: Bitmap, path: Option<PathBuf>, modified: bool) -> Res<()> {
        self.settle()?;
        self.image = image;
        self.history = History::default();
        self.captured = None;
        self.path = path;
        self.modified = modified;
        self.scroll = (0, 0);
        self.zoom = ACTUAL;
        self.title()
    }

    fn open(&mut self, path: PathBuf) -> Res<()> {
        self.x.set_busy(self.main.win, true)?;
        let result = files::load(&path);
        self.x.set_busy(self.main.win, false)?;
        match result {
            Ok(image) => self.replace(image, Some(path), false),
            Err(error) => self.message(format!("{} {}: {error}", tr("Tidak dapat membuka", "Cannot open"), path.display())),
        }
    }

    /// Saves to `path`; returns whether it worked.
    fn save_to(&mut self, path: &Path) -> Res<bool> {
        let Some((path, format)) = files::target(path) else {
            self.message(tr("Simpan sebagai .png, .bmp, atau .jpg", "Save as .png, .bmp or .jpg").into())?;
            return Ok(false);
        };
        self.settle()?;
        self.x.set_busy(self.main.win, true)?;
        let result = files::save(&self.image, &path, format);
        self.x.set_busy(self.main.win, false)?;
        match result {
            Ok(()) => {
                self.path = Some(path);
                self.modified = false;
                self.title()?;
                Ok(true)
            }
            Err(error) => {
                self.message(format!("{}: {error}", tr("Gagal menyimpan", "Could not save")))?;
                Ok(false)
            }
        }
    }

    fn show_dialog(&mut self, dialog: Dialog, size: (i32, i32), title: &str) -> Res<()> {
        self.close_dialog()?;
        let surface = self.x.window(size.0, size.1, title, &icons::app_icon(), Some(self.main.win))?;
        self.dialog = Some((surface, dialog));
        self.drag = None;
        self.repeat_at = None;
        Ok(())
    }

    /// Opens a message or question box in a window of its own size.
    fn show_box(&mut self, dialog: Dialog) -> Res<()> {
        let (size, title) = match &dialog {
            Dialog::Message(m) | Dialog::Unsaved(_, m) => (m.size(), m.title().to_string()),
            _ => return Ok(()),
        };
        self.show_dialog(dialog, size, &title)
    }

    fn close_dialog(&mut self) -> Res<()> {
        if let Some((surface, _)) = self.dialog.take() {
            self.x.conn.destroy_window(surface.win)?;
        }
        self.repeat_at = None;
        self.held = None;
        Ok(())
    }

    fn message(&mut self, text: String) -> Res<()> {
        eprintln!("rpaint: {text}");
        self.show_box(Dialog::Message(Box::new(MessageBox::message("Ruztpi Paint", &text))))
    }

    fn prompt(&mut self, kind: Ask) -> Res<()> {
        let (title, text) = match kind {
            Ask::New => (tr("Gambar baru", "New picture"), format!("{}x{}", self.image.w, self.image.h)),
            Ask::Size => (tr("Ukuran kanvas", "Canvas size"), format!("{}x{}", self.image.w, self.image.h)),
        };
        self.show_dialog(Dialog::Prompt { kind, text, error: false }, SMALL, title)
    }

    fn edit_color(&mut self, i: usize) -> Res<()> {
        let dialog = ColorDialog::new(self.palette[i]);
        let title = dialog.title();
        self.show_dialog(Dialog::Color(i, Box::new(dialog)), (ruztpi_dialog::COLOR_WIDTH, ruztpi_dialog::COLOR_HEIGHT), title)
    }

    fn file_dialog(&mut self, save: bool, then: Option<Next>) -> Res<()> {
        let dir = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(files::pictures_dir);
        let name = match (&self.path, save) {
            (Some(_), true) => self.name(),
            (None, true) if self.captured.is_some() => files::screenshot_path(&dir, self.captured.as_deref().unwrap_or(""))
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            (None, true) => tr("gambar.png", "picture.png").to_string(),
            _ => String::new(),
        };
        let title = if save { tr("Simpan sebagai", "Save As") } else { tr("Buka", "Open") };
        let files = if save {
            FileDialog::save(&dir, &name).extensions(&["png", "bmp", "jpg", "jpeg"]).type_label("PNG, BMP, JPEG")
        } else {
            FileDialog::open(&dir).extensions(&["png", "bmp", "jpg", "jpeg", "gif"]).type_label("PNG, BMP, JPEG, GIF")
        };
        let dialog = Dialog::File(Box::new(files.icon(FileIcon::Picture).current(self.path.as_deref())));
        self.pending = then;
        self.show_dialog(dialog, (ruztpi_dialog::WIDTH, ruztpi_dialog::HEIGHT), title)
    }

    /// Runs `next` now, or first asks about unsaved changes.
    fn guard(&mut self, next: Next) -> Res<()> {
        self.settle()?;
        if self.modified {
            let name = match self.path.as_deref().and_then(|p| p.file_name()) {
                Some(name) => name.to_string_lossy().into_owned(),
                None => tr("gambar ini", "this picture").to_string(),
            };
            return self.show_box(Dialog::Unsaved(next, Box::new(MessageBox::save_changes(&name))));
        }
        self.proceed(next)
    }

    fn proceed(&mut self, next: Next) -> Res<()> {
        match next {
            Next::New => self.prompt(Ask::New),
            Next::Open => self.file_dialog(false, None),
            Next::Shot(delay) => self.screenshot(delay),
            Next::Exit => {
                self.running = false;
                Ok(())
            }
        }
    }

    fn screenshot(&mut self, delay: Duration) -> Res<()> {
        self.x.conn.unmap_window(self.main.win)?;
        self.x.conn.flush()?;
        thread::sleep(delay);
        let shot = self.x.capture();
        self.x.conn.map_window(self.main.win)?;
        self.main.expose();
        match shot {
            Ok((w, h, px)) => {
                self.replace(Bitmap { w: w as i32, h: h as i32, px }, None, true)?;
                self.captured = Some(files::timestamp());
                Ok(())
            }
            Err(error) => self.message(format!("{}: {error}", tr("Gagal mengambil screenshot", "Screenshot failed"))),
        }
    }

    fn run(&mut self, cmd: Cmd) -> Res<()> {
        if !self.state().enabled(cmd) {
            return Ok(());
        }
        match cmd {
            Cmd::New => self.guard(Next::New)?,
            Cmd::Open => self.guard(Next::Open)?,
            Cmd::Save => match self.path.clone() {
                Some(path) if files::target(&path).is_some() => {
                    self.save_to(&path)?;
                }
                _ => self.file_dialog(true, None)?,
            },
            Cmd::SaveAs => self.file_dialog(true, None)?,
            Cmd::Shot => self.guard(Next::Shot(SHOT_PAUSE))?,
            Cmd::ShotDelayed => self.guard(Next::Shot(SHOT_DELAY))?,
            Cmd::Exit => self.guard(Next::Exit)?,
            Cmd::Undo => {
                self.settle()?;
                if self.history.undo(&mut self.image) {
                    self.modified = true;
                    self.title()?;
                }
                self.clamp_scroll();
            }
            Cmd::Redo => {
                self.settle()?;
                if self.history.redo(&mut self.image) {
                    self.modified = true;
                    self.title()?;
                }
                self.clamp_scroll();
            }
            Cmd::Copy => self.clipboard = self.selected(),
            Cmd::Cut => {
                self.clipboard = self.selected();
                self.delete_selection()?;
            }
            Cmd::Paste => self.paste()?,
            Cmd::Delete => self.delete_selection()?,
            Cmd::SelectAll => {
                self.choose(Tool::Select)?;
                self.settle()?;
                self.selection = Some(self.image.rect());
            }
            Cmd::ZoomIn => self.set_zoom(self.zoom + 1, None),
            Cmd::ZoomOut => self.set_zoom(self.zoom.saturating_sub(1), None),
            Cmd::Actual => self.set_zoom(ACTUAL, None),
            Cmd::Grid => self.grid = !self.grid,
            Cmd::FlipH => self.transform(|i| i.flip(true))?,
            Cmd::FlipV => self.transform(|i| i.flip(false))?,
            Cmd::Rotate => self.transform(|i| *i = i.rotated())?,
            Cmd::Invert => self.transform(Bitmap::invert)?,
            Cmd::Clear => {
                let bg = self.bg;
                self.transform(|i| i.fill_rect(i.rect(), bg))?;
            }
            Cmd::Crop => {
                if let Some(part) = self.selected() {
                    // Cropping ignores where a floating part came from.
                    self.begin();
                    self.floating = None;
                    self.selection = None;
                    self.image = part;
                    self.commit()?;
                    self.scroll = (0, 0);
                }
            }
            Cmd::Size => {
                self.settle()?;
                self.prompt(Ask::Size)?;
            }
            Cmd::About => {
                let title = concat!("Ruztpi Paint ", env!("CARGO_PKG_VERSION"));
                let lines = [title, "", tr("Untuk Raspberry Pi 1 dan Alpine Linux.", "For Raspberry Pi 1 and Alpine Linux."), tr("Lisensi MIT.", "MIT license.")];
                let about = MessageBox::about(tr("Tentang rpaint", "About rpaint"), &lines, &icons::app_icon());
                self.show_box(Dialog::Message(Box::new(about)))?;
            }
        }
        Ok(())
    }

    fn key(&mut self, e: &KeyPressEvent) -> Res<()> {
        let symbol = self.x.symbol(e);
        let has = |m: ModMask| u16::from(e.state) & u16::from(m) != 0;
        let (ctrl, alt) = (has(ModMask::CONTROL), has(ModMask::M1));
        match self.menu.key(&self.state(), symbol, alt) {
            Hit::Outside => {}
            Hit::Used => return Ok(()),
            Hit::Run(cmd) => return self.run(cmd),
        }
        if alt {
            return Ok(());
        }
        if ctrl {
            let cmd = match symbol | 0x20 {
                0x6e => Cmd::New,
                0x6f => Cmd::Open,
                0x73 => Cmd::Save,
                0x71 => Cmd::Exit,
                0x7a => Cmd::Undo,
                0x79 => Cmd::Redo,
                0x78 => Cmd::Cut,
                0x63 => Cmd::Copy,
                0x76 => Cmd::Paste,
                0x61 => Cmd::SelectAll,
                0x67 => Cmd::Grid,
                0x72 => Cmd::Rotate,
                0x69 => Cmd::Invert,
                0x65 => Cmd::Size,
                0x31 => Cmd::Actual,
                _ => return Ok(()),
            };
            return self.run(cmd);
        }
        if let Some(t) = &mut self.typing {
            match symbol {
                0xff1b => self.typing = None,
                0xff0d => self.settle()?,
                0xff08 => {
                    t.text.pop();
                }
                _ => t.text.push_str(&self.x.typed(e)),
            }
            return Ok(());
        }
        let step = if has(ModMask::SHIFT) { 10 } else { 1 };
        match symbol {
            0xff61 => self.run(Cmd::Shot)?,
            0xffff | 0xff08 => self.run(Cmd::Delete)?,
            0x2b | 0x3d => self.run(Cmd::ZoomIn)?,
            0x2d => self.run(Cmd::ZoomOut)?,
            0xff1b if matches!(self.drag, Some(Drag::Resize { .. })) => self.drag = None,
            0xff1b => {
                if self.floating.is_some() || self.selection.is_some() {
                    self.settle()?;
                }
            }
            0xff0d => self.settle()?,
            0xff51..=0xff54 => {
                let (dx, dy) = [(-1, 0), (0, -1), (1, 0), (0, 1)][(symbol - 0xff51) as usize];
                if self.selection.is_some() {
                    self.lift();
                    if let Some(f) = &mut self.floating {
                        f.x += dx * step;
                        f.y += dy * step;
                        self.selection = Some(Rect::new(f.x, f.y, f.image.w, f.image.h));
                    }
                } else {
                    self.scroll.0 += dx * step * 32;
                    self.scroll.1 += dy * step * 32;
                    self.clamp_scroll();
                }
            }
            _ => {
                if let Some(tool) = Tool::key(symbol) {
                    self.choose(tool)?;
                }
            }
        }
        Ok(())
    }

    fn is_double(&mut self, e: &ButtonPressEvent) -> bool {
        let (x, y) = (i32::from(e.event_x), i32::from(e.event_y));
        let (time, px, py) = self.click;
        let double = e.time.wrapping_sub(time) < DOUBLE_CLICK && (x - px).abs() < 4 && (y - py).abs() < 4;
        self.click = if double { (0, i32::MIN / 2, 0) } else { (e.time, x, y) };
        double
    }

    fn press(&mut self, e: &ButtonPressEvent) -> Res<()> {
        let (x, y) = (i32::from(e.event_x), i32::from(e.event_y));
        let state = u16::from(e.state);
        let right = e.detail == 3;
        match e.detail {
            1 | 3 => {}
            4 | 5 if self.menu.open.is_none() => {
                let down = e.detail == 5;
                if state & u16::from(ModMask::CONTROL) != 0 {
                    let zoom = if down { self.zoom.saturating_sub(1) } else { self.zoom + 1 };
                    self.set_zoom(zoom, Some((x, y)));
                } else {
                    let d = if down { 48 } else { -48 };
                    if state & u16::from(ModMask::SHIFT) != 0 { self.scroll.0 += d } else { self.scroll.1 += d }
                    self.clamp_scroll();
                }
                return Ok(());
            }
            _ => return Ok(()),
        }
        // A second button during a drag cancels nothing and starts nothing.
        if self.drag.is_some() {
            return Ok(());
        }
        if self.menu.press(&mut self.fonts, self.main.canvas.w, x, y) == Hit::Used {
            self.drag = Some(Drag::Button);
            return Ok(());
        }
        let double = self.is_double(e);
        for vertical in [false, true] {
            let Some(bar) = self.scroll_bar(vertical) else { continue };
            if let Some(part) = bar.hit(x, y) {
                self.drag = Some(Drag::Bar { vertical, part, offset: bar.grab(x, y) });
                self.scroll_to(vertical, bar.stepped(part, 32));
                self.repeat_at = Some(Instant::now() + REPEAT_DELAY);
                return Ok(());
            }
        }
        if !right {
            if let Some(handle) = self.layout().handle_at(x, y, self.scroll) {
                self.settle()?;
                let o = self.layout().origin(self.scroll);
                let z = self.scale();
                let grab = (x - o.0 - view::shown(self.image.w, z), y - o.1 - view::shown(self.image.h, z));
                self.drag = Some(Drag::Resize { handle, grab, size: (self.image.w, self.image.h) });
                return Ok(());
            }
        }
        match self.layout().spot(x, y) {
            Some(Spot::Tool(tool)) => self.choose(tool)?,
            Some(Spot::Option(i)) => self.option(i),
            Some(Spot::Color(i)) => {
                if double {
                    return self.edit_color(i);
                }
                if right { self.bg = self.palette[i] } else { self.fg = self.palette[i] }
            }
            Some(Spot::Swap) => std::mem::swap(&mut self.fg, &mut self.bg),
            Some(Spot::Canvas) => self.canvas_press(x, y, right)?,
            None => {}
        }
        Ok(())
    }

    fn option(&mut self, i: usize) {
        match self.tool {
            Tool::Brush => self.sizes[0] = i.min(SIZES.len() - 1),
            Tool::Eraser => self.sizes[1] = i.min(SIZES.len() - 1),
            Tool::Line => self.sizes[2] = i.min(SIZES.len() - 1),
            Tool::Rectangle | Tool::Ellipse => match i {
                0..=2 => self.fill = [Fill::Outline, Fill::Both, Fill::Solid][i],
                _ => self.sizes[2] = (i - 3).min(SIZES.len() - 1),
            },
            Tool::Text => self.text_size = i.min(TEXT_SIZES.len() - 1),
            Tool::Zoom => self.set_zoom(i, None),
            _ => {}
        }
    }

    fn canvas_press(&mut self, x: i32, y: i32, right: bool) -> Res<()> {
        let at = self.pixel_at(x, y);
        let color = if right { self.bg } else { self.fg };
        match self.tool {
            Tool::Pencil | Tool::Brush | Tool::Eraser => {
                self.begin();
                // The right button of the eraser paints the foreground colour.
                let color = match (self.tool, right) {
                    (Tool::Eraser, false) => self.bg,
                    (Tool::Eraser, true) => self.fg,
                    _ => color,
                };
                let width = self.pen.width(self.size());
                let painted = self.stroke(at, at, (width, width), color);
                self.stale.paint(painted);
                self.drag = Some(Drag::Stroke { last: at, color, width });
            }
            Tool::Fill => {
                self.begin();
                self.image.flood(at.0, at.1, color);
                self.commit()?;
            }
            Tool::Picker => {
                if let Some(c) = self.image.get(at.0, at.1) {
                    if right { self.bg = c } else { self.fg = c }
                    self.tool = self.previous;
                }
            }
            Tool::Zoom => {
                let zoom = if right { self.zoom.saturating_sub(1) } else { self.zoom + 1 };
                self.set_zoom(zoom, Some((x, y)));
            }
            Tool::Line | Tool::Rectangle | Tool::Ellipse => {
                self.begin();
                let other = if right { self.fg } else { self.bg };
                self.drag = Some(Drag::Shape { from: at, fg: color, bg: other, to: None });
                self.shape(at, false);
            }
            Tool::Text => {
                self.settle()?;
                if self.image.rect().contains(at.0, at.1) {
                    self.typing = Some(Typing { x: at.0, y: at.1, text: String::new() });
                }
            }
            Tool::Select => {
                if self.selection.is_some_and(|r| r.contains(at.0, at.1)) {
                    self.lift();
                    if let Some(f) = &self.floating {
                        self.drag = Some(Drag::Move { offset: (at.0 - f.x, at.1 - f.y) });
                    }
                } else {
                    self.settle()?;
                    self.drag = Some(Drag::Select { from: self.clamp_point(at) });
                }
            }
        }
        Ok(())
    }

    fn clamp_point(&self, p: (i32, i32)) -> (i32, i32) {
        (p.0.clamp(0, self.image.w - 1), p.1.clamp(0, self.image.h - 1))
    }

    fn size(&self) -> i32 {
        match self.tool {
            Tool::Brush => SIZES[self.sizes[0]],
            Tool::Eraser => SIZES[self.sizes[1]] * 2,
            Tool::Line | Tool::Rectangle | Tool::Ellipse => SIZES[self.sizes[2]],
            _ => 1,
        }
    }

    /// Paints one segment and returns the picture pixels it may have touched.
    fn stroke(&mut self, a: (i32, i32), b: (i32, i32), widths: (i32, i32), color: u32) -> Rect {
        self.image.taper(a, b, widths, self.tool == Tool::Eraser, color);
        let size = widths.0.max(widths.1);
        let r = span(a, b);
        Rect::new(r.x - size, r.y - size, r.w + 2 * size, r.h + 2 * size)
    }

    /// Redraws the preview of a shape from its start to `to`.
    fn shape(&mut self, mut to: (i32, i32), square: bool) {
        let size = self.size();
        let tool = self.tool;
        let fill = self.fill;
        let (Some(Drag::Shape { from, fg, bg, to: shown }), Some(before)) = (&mut self.drag, &self.before) else {
            return;
        };
        if square {
            to = constrain(*from, to, tool == Tool::Line);
        }
        let shape = match tool {
            Tool::Line => Shape::Line,
            _ if fill != Fill::Outline => Shape::Filled,
            Tool::Rectangle => Shape::Frame,
            _ => Shape::Oval,
        };
        // Only what the last preview covered is restored; copying a large picture is slow.
        if let Some(last) = *shown {
            for part in shape_parts(shape, *from, last, size) {
                self.image.restore(before, part);
                self.stale.paint(part);
            }
        }
        let r = span(*from, to);
        match tool {
            Tool::Line => self.image.line(*from, to, size, *fg),
            Tool::Rectangle => self.image.rectangle(r, size, fill, *fg, *bg),
            _ => self.image.ellipse(r, size, fill, *fg, *bg),
        }
        *shown = Some(to);
        for part in shape_parts(shape, *from, to, size) {
            self.stale.paint(part);
        }
    }

    fn scroll_to(&mut self, vertical: bool, to: i32) {
        if vertical { self.scroll.1 = to } else { self.scroll.0 = to }
        self.clamp_scroll();
    }

    fn motion(&mut self, x: i32, y: i32, state: u16) {
        self.menu.motion(&mut self.fonts, self.main.canvas.w, x, y);
        let at = self.pixel_at(x, y);
        self.pointer = (self.layout().spot(x, y) == Some(Spot::Canvas) && self.image.rect().contains(at.0, at.1))
            .then_some(at);
        match self.drag {
            Some(Drag::Stroke { last, color, width }) => {
                let next = self.pen.width(self.size());
                let painted = self.stroke(last, at, (width, next), color);
                self.drag = Some(Drag::Stroke { last: at, color, width: next });
                self.stale.paint(painted);
            }
            Some(Drag::Shape { .. }) => self.shape(at, state & u16::from(ModMask::SHIFT) != 0),
            Some(Drag::Select { from }) => {
                let to = self.clamp_point(at);
                self.selection = (from != to).then(|| span(from, to));
            }
            Some(Drag::Move { offset }) => {
                if let Some(f) = &mut self.floating {
                    f.x = at.0 - offset.0;
                    f.y = at.1 - offset.1;
                    self.selection = Some(Rect::new(f.x, f.y, f.image.w, f.image.h));
                }
            }
            Some(Drag::Bar { vertical, part: Part::Thumb, offset }) => {
                if let Some(bar) = self.scroll_bar(vertical) {
                    self.scroll_to(vertical, bar.dragged(x, y, offset));
                }
            }
            Some(Drag::Resize { handle, grab, .. }) => {
                let o = self.layout().origin(self.scroll);
                let size = resized_to((self.image.w, self.image.h), handle, (x - o.0 - grab.0, y - o.1 - grab.1), self.scale());
                self.drag = Some(Drag::Resize { handle, grab, size });
            }
            _ => {}
        }
        // The arrow stays during a drag, wherever the pointer goes.
        let arrow = match self.drag {
            Some(Drag::Resize { handle, .. }) => Some(handle),
            None if self.menu.open.is_none() => self.layout().handle_at(x, y, self.scroll),
            _ => None,
        };
        if arrow != self.arrow {
            self.arrow = arrow;
            let which = arrow.and_then(|a| Handle::ALL.iter().position(|&h| h == a));
            // Only decoration: a failure here is not worth ending the program for.
            let _ = self.x.set_resize_cursor(self.main.win, which);
        }
    }

    fn release(&mut self, x: i32, y: i32) -> Res<()> {
        self.repeat_at = None;
        match self.drag.take() {
            Some(Drag::Stroke { .. } | Drag::Shape { .. }) => self.commit()?,
            Some(Drag::Resize { size: (w, h), .. }) => {
                if (w, h) != (self.image.w, self.image.h) {
                    let bg = self.bg;
                    self.transform(|i| *i = i.resized(w, h, bg))?;
                }
            }
            Some(Drag::Button) | None => {
                let state = self.state();
                if let Hit::Run(cmd) = self.menu.release(&mut self.fonts, &state, self.main.canvas.w, x, y) {
                    self.run(cmd)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn dialog_event(&mut self, event: &Event) -> Res<()> {
        let double = match event {
            Event::ButtonPress(e) if e.detail == 1 => self.is_double(e),
            _ => false,
        };
        let symbol = match event {
            Event::KeyPress(e) => self.x.symbol(e),
            _ => 0,
        };
        let held = self.held;
        let Some((surface, dialog)) = &mut self.dialog else { return Ok(()) };
        match event {
            Event::Expose(_) => surface.expose(),
            Event::ClientMessage(_) => return self.close_dialog(),
            _ => {}
        }
        if let Dialog::File(d) = dialog {
            let outcome = match event {
                Event::KeyPress(e) => {
                    let ctrl = u16::from(e.state) & u16::from(ModMask::CONTROL | ModMask::M1) != 0;
                    let typed = if ctrl { symbol } else { self.x.typed_symbol(e) };
                    d.key_with(typed, ctrl, u16::from(e.state) & u16::from(ModMask::SHIFT) != 0)
                }
                Event::ButtonPress(e) if e.detail == 1 => {
                    self.repeat_at = Some(Instant::now() + REPEAT_DELAY);
                    d.press(e.event_x.into(), e.event_y.into(), double)
                }
                Event::ButtonPress(e) if matches!(e.detail, 4 | 5) => {
                    d.wheel(e.detail == 5);
                    Outcome::Stay
                }
                Event::MotionNotify(e) => {
                    d.motion(e.event_x.into(), e.event_y.into());
                    Outcome::Stay
                }
                Event::ButtonRelease(e) if e.detail == 1 => {
                    self.repeat_at = None;
                    d.release(e.event_x.into(), e.event_y.into())
                }
                _ => Outcome::Stay,
            };
            return match outcome {
                Outcome::Stay => Ok(()),
                Outcome::Cancel => self.close_dialog(),
                Outcome::Accept(path) => self.chosen(path),
            };
        }
        if let Dialog::Message(m) | Dialog::Unsaved(_, m) = dialog {
            let answer = match event {
                Event::KeyPress(_) => m.key(symbol),
                Event::ButtonPress(e) if e.detail == 1 => {
                    m.press(e.event_x.into(), e.event_y.into());
                    None
                }
                Event::ButtonRelease(e) if e.detail == 1 => m.release(e.event_x.into(), e.event_y.into()),
                _ => None,
            };
            return match answer {
                Some(Answer::Yes | Answer::Ok) => self.answer(0),
                Some(Answer::No) => self.answer(1),
                Some(Answer::Cancel) => self.answer(2),
                None => Ok(()),
            };
        }
        if let Dialog::Color(i, d) = dialog {
            let i = *i;
            let outcome = match event {
                Event::KeyPress(_) => d.key(symbol),
                Event::ButtonPress(e) if e.detail == 1 => {
                    d.press(e.event_x.into(), e.event_y.into());
                    ColorOutcome::Stay
                }
                Event::MotionNotify(e) => {
                    d.motion(e.event_x.into(), e.event_y.into());
                    ColorOutcome::Stay
                }
                Event::ButtonRelease(e) if e.detail == 1 => d.release(e.event_x.into(), e.event_y.into()),
                _ => ColorOutcome::Stay,
            };
            return match outcome {
                ColorOutcome::Stay => Ok(()),
                ColorOutcome::Cancel => self.close_dialog(),
                ColorOutcome::Accept(color) => {
                    self.palette[i] = color;
                    self.fg = color;
                    self.close_dialog()
                }
            };
        }
        // The input box: the number of the button that was used.
        let count = 2;
        let spot = |x: i16, y: i16| button_rects(count).position(|r| r.contains(x.into(), y.into()));
        let choice = match event {
            Event::ButtonPress(e) if e.detail == 1 => {
                self.held = spot(e.event_x, e.event_y);
                None
            }
            Event::ButtonRelease(e) if e.detail == 1 => {
                self.held = None;
                spot(e.event_x, e.event_y).filter(|&i| held == Some(i))
            }
            Event::KeyPress(_) => match (symbol, &mut *dialog) {
                (0xff1b, _) => Some(count - 1),
                (0xff0d, _) => Some(0),
                (0xff08, Dialog::Prompt { text, error, .. }) => {
                    text.pop();
                    *error = false;
                    None
                }
                (_, Dialog::Prompt { text, error, .. }) => {
                    if text.len() < 12 {
                        text.extend(character(symbol));
                        *error = false;
                    }
                    None
                }
                _ => None,
            },
            _ => None,
        };
        match choice {
            Some(i) => self.answer(i),
            None => Ok(()),
        }
    }

    /// A button of a small dialog.
    fn answer(&mut self, button: usize) -> Res<()> {
        let Some((_, dialog)) = &mut self.dialog else { return Ok(()) };
        match dialog {
            Dialog::Message(_) | Dialog::File(_) | Dialog::Color(..) => self.close_dialog(),
            &mut Dialog::Unsaved(next, _) => {
                self.close_dialog()?;
                match button {
                    0 => match self.path.clone().filter(|p| files::target(p).is_some()) {
                        Some(path) => {
                            if self.save_to(&path)? {
                                self.proceed(next)?;
                            }
                            Ok(())
                        }
                        None => self.file_dialog(true, Some(next)),
                    },
                    1 => self.proceed(next),
                    _ => Ok(()),
                }
            }
            Dialog::Prompt { kind, text, error } => {
                let kind = *kind;
                if button != 0 {
                    return self.close_dialog();
                }
                match (kind, parse_size(text)) {
                    (Ask::New, Some((w, h))) => {
                        self.close_dialog()?;
                        let bg = self.bg;
                        self.replace(Bitmap::new(w, h, bg), None, false)
                    }
                    (Ask::Size, Some((w, h))) => {
                        self.close_dialog()?;
                        let bg = self.bg;
                        self.transform(|i| *i = i.resized(w, h, bg))
                    }
                    _ => {
                        *error = true;
                        Ok(())
                    }
                }
            }
        }
    }

    /// The file dialog returned a path.
    fn chosen(&mut self, path: PathBuf) -> Res<()> {
        let save = matches!(&self.dialog, Some((_, Dialog::File(d))) if d.is_save());
        self.close_dialog()?;
        if !save {
            return self.open(path);
        }
        // The dialog already asked before replacing a file.
        self.finish_save(&path)
    }

    /// Saves, then goes on with what was waiting for it.
    fn finish_save(&mut self, path: &Path) -> Res<()> {
        let next = self.pending.take();
        match (self.save_to(path)?, next) {
            (true, Some(next)) => self.proceed(next),
            _ => Ok(()),
        }
    }

    fn event(&mut self, event: Event) -> Res<()> {
        let window = match &event {
            Event::KeyPress(e) => e.event,
            Event::ButtonPress(e) | Event::ButtonRelease(e) => e.event,
            Event::MotionNotify(e) => e.event,
            Event::LeaveNotify(e) => e.event,
            Event::Expose(e) => e.window,
            Event::ConfigureNotify(e) => e.window,
            Event::ClientMessage(e) if e.data.as_data32()[0] == self.x.a.WM_DELETE_WINDOW => e.window,
            Event::MappingNotify(_) => return self.x.load_keys(),
            // For example a window that vanished while a request was on its way.
            Event::Error(e) => {
                eprintln!("rpaint: X11 {:?}", e.error_kind);
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.damage(window, &event);
        if window != self.main.win {
            if self.dialog.as_ref().is_some_and(|d| d.0.win == window) {
                return self.dialog_event(&event);
            }
            return Ok(());
        }
        match event {
            Event::Expose(_) => self.main.expose(),
            Event::ConfigureNotify(e) => {
                let (w, h) = (i32::from(e.width), i32::from(e.height));
                if (w, h) != (self.main.canvas.w, self.main.canvas.h) {
                    self.main.canvas = Canvas::new(w, h);
                    self.clamp_scroll();
                }
            }
            // The main window waits while a dialog is open.
            _ if self.dialog.is_some() => {
                if let (Event::ButtonPress(_), Some((dialog, _))) = (&event, &self.dialog) {
                    let raise = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                    self.x.conn.configure_window(dialog.win, &raise)?;
                }
            }
            Event::ClientMessage(_) => self.guard(Next::Exit)?,
            Event::KeyPress(e) => self.key(&e)?,
            Event::ButtonPress(e) => self.press(&e)?,
            Event::MotionNotify(e) => self.motion(e.event_x.into(), e.event_y.into(), e.state.into()),
            Event::ButtonRelease(e) if matches!(e.detail, 1 | 3) => {
                self.release(e.event_x.into(), e.event_y.into())?
            }
            Event::LeaveNotify(_) => self.pointer = None,
            _ => {}
        }
        Ok(())
    }

    /// Notes what an event will change. Painting, choosing a tool or a colour and merely
    /// moving the pointer are frequent, and a whole window is slow to draw on a Pi 1.
    /// What strokes and shapes paint is added by them.
    fn damage(&mut self, window: Window, event: &Event) {
        // Nothing open or floating that the event could close or put down.
        let quiet = window == self.main.win
            && self.dialog.is_none()
            && self.menu.open.is_none()
            && self.floating.is_none()
            && self.typing.is_none()
            && self.selection.is_none();
        let painting = matches!(self.drag, None | Some(Drag::Stroke { .. } | Drag::Shape { .. }));
        match event {
            Event::MotionNotify(_) | Event::LeaveNotify(_) if quiet && painting => {}
            Event::ButtonRelease(e) if quiet && painting && matches!(e.detail, 1 | 3) => {}
            Event::ButtonPress(e) if quiet && self.drag.is_none() && matches!(e.detail, 1 | 3) => {
                let (x, y) = (i32::from(e.event_x), i32::from(e.event_y));
                let layout = self.layout();
                let bars = [false, true].into_iter().filter_map(|v| self.scroll_bar(v));
                if bars.into_iter().any(|bar| bar.hit(x, y).is_some()) || layout.handle_at(x, y, self.scroll).is_some() {
                    self.stale.all = true;
                    return;
                }
                match layout.spot(x, y) {
                    Some(Spot::Tool(_) | Spot::Color(_) | Spot::Swap) => self.stale.panels = true,
                    Some(Spot::Option(_)) if self.tool != Tool::Zoom => self.stale.panels = true,
                    Some(Spot::Canvas) if self.tool.draws() => {}
                    _ => self.stale.all = true,
                }
            }
            _ => self.stale.all = true,
        }
        self.stale.status = true;
    }

    /// Brings the window up to date with as little work as the events allow.
    fn refresh(&mut self) -> Res<()> {
        let stale = std::mem::replace(&mut self.stale, Stale::NOTHING);
        if stale.all {
            self.draw();
            return self.x.present(&mut self.main);
        }
        let layout = self.layout();
        for &part in &stale.ink {
            let c = &mut self.main.canvas;
            let changed = view::draw_changed(c, &layout, &self.image, ZOOMS[self.zoom], self.scroll, self.grid, part);
            self.x.present_part(&mut self.main, changed)?;
        }
        if stale.panels {
            let chosen = self.marked();
            let c = &mut self.main.canvas;
            view::draw_toolbox(c, &mut self.fonts, &layout, self.tool, &chosen);
            view::draw_palette(c, &layout, &self.palette, self.fg, self.bg);
            for part in view::panels(c) {
                self.x.present_part(&mut self.main, part)?;
            }
        }
        if stale.status {
            let bar = self.draw_status();
            self.x.present_part(&mut self.main, bar)?;
        }
        Ok(())
    }

    /// The marked choices of the current tool.
    fn marked(&self) -> Vec<usize> {
        match self.tool {
            Tool::Brush => vec![self.sizes[0]],
            Tool::Eraser => vec![self.sizes[1]],
            Tool::Line => vec![self.sizes[2]],
            Tool::Rectangle | Tool::Ellipse => vec![self.fill as usize, 3 + self.sizes[2]],
            Tool::Text => vec![self.text_size],
            Tool::Zoom => vec![self.zoom],
            _ => Vec::new(),
        }
    }

    /// Draws the status bar and returns where it is.
    fn draw_status(&mut self) -> Rect {
        let position = self.pointer.map_or_else(String::new, |p| format!("{}, {}", p.0, p.1));
        let selection = self.selection.map_or_else(String::new, |r| format!("{} x {}", r.w, r.h));
        let (w, h) = match self.drag {
            Some(Drag::Resize { size, .. }) => size,
            _ => (self.image.w, self.image.h),
        };
        let size = format!("{w} x {h}");
        let zoom = format!("{}%", self.scale());
        let c = &mut self.main.canvas;
        view::draw_status(c, &mut self.fonts, self.tool.hint(), [&position, &selection, &size, &zoom])
    }

    fn draw(&mut self) {
        let layout = self.layout();
        let bars = [layout.scroll_bar(false, self.scroll), layout.scroll_bar(true, self.scroll)];
        let c = &mut self.main.canvas;
        let scale = ZOOMS[self.zoom];
        view::draw_picture(c, &layout, &self.image, scale, self.scroll, self.grid);
        let origin = layout.origin(self.scroll);
        if let Some(f) = &self.floating {
            view::draw_part(c, &layout, origin, &f.image, (f.x, f.y), scale);
        }
        if let Some(t) = &self.typing {
            let size = TEXT_SIZES[self.text_size];
            let width = self.fonts.stamp_width(&t.text, size);
            // Draw onto a copy of the pixels under the text, so it looks as it will land.
            // Right-to-left text grows to the left of the place clicked, the caret at its left end.
            let x = self.fonts.stamp_left(&t.text, size, t.x);
            let (left, caret) = if x < t.x { (x - 1, 0) } else { (x, width) };
            let mut preview = self.image.crop(Rect::new(left, t.y, width + 2, size + size / 4));
            self.fonts.stamp(&mut preview, x - left, 0, &t.text, size, self.fg);
            preview.fill_rect(Rect::new(caret, 0, 1, size), self.fg);
            view::draw_part(c, &layout, origin, &preview, (left, t.y), scale);
        }
        if let Some(r) = self.selection {
            view::marquee(c, &layout, origin, r, scale);
        }
        view::draw_handles(c, &layout, self.scroll);
        // The outline of the canvas being dragged out.
        let resizing = match self.drag {
            Some(Drag::Resize { size, .. }) => Some(size),
            _ => None,
        };
        if let Some((w, h)) = resizing {
            view::marquee(c, &layout, origin, Rect::new(0, 0, w, h), scale);
        }
        for bar in bars.iter().flatten() {
            let pressed = match self.drag {
                Some(Drag::Bar { vertical, part, .. }) if vertical == bar.vertical => Some(part),
                _ => None,
            };
            bar.draw(c, pressed);
        }
        let chosen = self.marked();
        let c = &mut self.main.canvas;
        view::draw_toolbox(c, &mut self.fonts, &layout, self.tool, &chosen);
        view::draw_palette(c, &layout, &self.palette, self.fg, self.bg);
        self.draw_status();
        let c = &mut self.main.canvas;
        self.menu.draw_bar(c, &mut self.fonts);
        let state = self.state();
        self.menu.draw_drop_down(&mut self.main.canvas, &mut self.fonts, &state);
    }

    fn draw_dialog(&mut self) {
        let held = self.held;
        let Some((surface, dialog)) = &mut self.dialog else { return };
        let (c, f) = (&mut surface.canvas, &mut self.fonts);
        let (text, error) = match dialog {
            Dialog::File(d) => return c.px.copy_from_slice(d.render()),
            Dialog::Message(m) | Dialog::Unsaved(_, m) => return c.px.copy_from_slice(m.render()),
            Dialog::Color(_, d) => return c.px.copy_from_slice(d.render()),
            Dialog::Prompt { text, error, .. } => (text, error),
        };
        c.fill(Rect::new(0, 0, c.w, c.h), FACE);
        c.field(FIELD, LIGHT);
        f.text(c, FIELD.x + 6, FIELD.y + 4, text, DARK);
        c.fill(Rect::new(FIELD.x + 6 + f.width(text), FIELD.y + 4, 1, 14), DARK);
        let text = tr("Lebar x tinggi, piksel (maks. 2048):", "Width x height in pixels (max 2048):");
        if *error {
            f.text(c, FIELD.x, FIELD.y + 26, tr("Isian tidak dikenali", "Not understood"), 0xb8143c);
        }
        let labels = ["OK", tr("Batal", "Cancel")];
        for (i, line) in f.wrap(text, c.w - 32).iter().take(4).enumerate() {
            f.text(c, 16, 18 + i as i32 * 16, line, DARK);
        }
        for (i, (rect, label)) in button_rects(labels.len()).zip(labels).enumerate() {
            button(c, f, rect, label, held == Some(i));
        }
    }

    fn timers(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.repeat_at.is_some_and(|at| at <= now) {
            self.stale.all = true;
            let held = match (&mut self.dialog, &self.drag) {
                (Some((_, Dialog::File(d))), _) => d.repeat(),
                (None, &Some(Drag::Bar { vertical, part, .. })) if part != Part::Thumb => {
                    if let Some(bar) = self.scroll_bar(vertical) {
                        self.scroll_to(vertical, bar.stepped(part, 32));
                    }
                    true
                }
                _ => false,
            };
            self.repeat_at = held.then(|| now + REPEAT_INTERVAL);
        }
        self.repeat_at
    }

    /// Handles an event as it came from the server; `false` when there was nothing in it.
    fn incoming(&mut self, event: Event) -> Res<bool> {
        match self.pen.translate(&self.x, event) {
            Some(event) => self.event(event).map(|()| true),
            None => Ok(false),
        }
    }

    /// Handles what has queued up. Of a run of movements only the last one counts, so a
    /// shape keeps up with a fast pen; a freehand stroke needs every one.
    fn drain(&mut self) -> Res<()> {
        let mut moved = None;
        while let Some(event) = self.x.conn.poll_for_event()? {
            let Some(event) = self.pen.translate(&self.x, event) else { continue };
            let skippable = matches!(&event, Event::MotionNotify(e) if e.event == self.main.win)
                && !matches!(self.drag, Some(Drag::Stroke { .. }));
            if skippable {
                moved = Some(event);
                continue;
            }
            if let Some(motion) = moved.take() {
                self.event(motion)?;
            }
            self.event(event)?;
        }
        match moved {
            Some(motion) => self.event(motion),
            None => Ok(()),
        }
    }

    fn main_loop(&mut self) -> Res<()> {
        while self.running {
            self.drain()?;
            let wake = self.timers();
            if !self.running {
                break;
            }
            self.refresh()?;
            self.draw_dialog();
            if let Some((surface, _)) = &mut self.dialog {
                self.x.present(surface)?;
            }
            self.x.conn.flush()?;
            match wake {
                // Sleeps in the kernel until something happens: no CPU use while idle.
                None => loop {
                    let event = self.x.conn.wait_for_event()?;
                    if self.incoming(event)? {
                        break;
                    }
                },
                Some(at) => {
                    while Instant::now() < at {
                        if let Some(event) = self.x.conn.poll_for_event()? {
                            if self.incoming(event)? {
                                break;
                            }
                            continue;
                        }
                        thread::sleep(TICK.min(at.saturating_duration_since(Instant::now())));
                    }
                }
            }
        }
        Ok(())
    }
}

/// The smallest rectangle around both.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
}

/// The buttons of a small dialog, centred.
fn button_rects(count: usize) -> impl Iterator<Item = Rect> {
    let shift = (3 - count as i32) * 45;
    BUTTONS.iter().take(count).map(move |r| Rect::new(r.x + shift, r.y, r.w, r.h))
}

/// The character of a key symbol.
fn character(symbol: u32) -> Option<char> {
    match symbol {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(symbol),
        0x0100_0100..=0x0110_ffff => char::from_u32(symbol - 0x0100_0000),
        _ => None,
    }
}

/// The size after dragging a handle to `to`, measured in screen pixels from the picture corner.
fn resized_to(now: (i32, i32), handle: Handle, to: (i32, i32), scale: i32) -> (i32, i32) {
    let side = |d: i32| view::pixel(d + scale / 200, scale).clamp(1, MAX_SIDE as i32);
    let (across, down) = handle.moves();
    (if across { side(to.0) } else { now.0 }, if down { side(to.1) } else { now.1 })
}

/// Snaps the end of a shape: squares and circles, or lines at multiples of 45 degrees.
fn constrain(from: (i32, i32), to: (i32, i32), line: bool) -> (i32, i32) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (ax, ay) = (dx.abs(), dy.abs());
    if line && ax > 2 * ay {
        return (to.0, from.1);
    }
    if line && ay > 2 * ax {
        return (from.0, to.1);
    }
    let side = ax.max(ay);
    (from.0 + side * dx.signum(), from.1 + side * dy.signum())
}

fn parse_size(text: &str) -> Option<(i32, i32)> {
    let (w, h) = text.split_once(['x', 'X', '*'])?;
    let side = |s: &str| s.trim().parse().ok().filter(|&n| (1..=MAX_SIDE as i32).contains(&n));
    Some((side(w)?, side(h)?))
}

const USAGE: &str = "\
rpaint [FILE]
rpaint --screenshot [--window | --area] [--delay SECONDS]
                                   capture the screen, the active window, or a rectangle
                                   dragged with the mouse, and open it
rpaint --screenshot [--window | --area] --save [FILE] [--delay SECONDS]
                                   capture and save without opening it";

#[derive(Debug, PartialEq, Default)]
struct Args {
    file: Option<PathBuf>,
    shot: bool,
    save: bool,
    /// Only the active window, with its frame.
    window: bool,
    /// Only a rectangle that the user drags.
    area: bool,
    delay: Option<u64>,
}

fn parse_args(args: impl Iterator<Item = std::ffi::OsString>) -> Option<Args> {
    let mut out = Args::default();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--screenshot") => out.shot = true,
            Some("--save") => out.save = true,
            Some("--window") => out.window = true,
            Some("--area") => out.area = true,
            Some("--delay") => out.delay = Some(args.next()?.to_str()?.parse().ok().filter(|&s| s <= 3600)?),
            Some(s) if s.starts_with('-') => return None,
            _ if out.file.is_none() => out.file = Some(arg.into()),
            _ => return None,
        }
    }
    // A file name only makes sense to open or to save to.
    let valid = if out.shot {
        (out.save || out.file.is_none()) && !(out.window && out.area)
    } else {
        !out.save && !out.window && !out.area && out.delay.is_none()
    };
    valid.then_some(out)
}

fn start(args: Args) -> Res<()> {
    if args.shot {
        let pause = args.delay.map_or(SHOT_PAUSE, |s| Duration::from_secs(s).max(SHOT_PAUSE));
        thread::sleep(pause);
        let x = X::open()?;
        // Before the capture, which may take a while, so that nothing moves in between.
        let window = if args.window { x.active_window() } else { None };
        let (w, h, px) = x.capture()?;
        let stamp = files::timestamp();
        let mut image = Bitmap { w: w as i32, h: h as i32, px };
        // Without an active window the whole screen is the best there is.
        if let Some((x, y, w, h)) = window {
            image = image.crop(draw::Rect::new(x, y, w, h));
        }
        // The rectangle is chosen on the captured picture, so the screen holds still.
        if args.area {
            let Some(chosen) = area::select(&x, &image)? else { return Ok(()) };
            image = image.crop(chosen);
        }
        if args.save {
            let path = args.file.unwrap_or_else(|| files::screenshot_path(&files::pictures_dir(), &stamp));
            let (path, format) = files::target(&path).ok_or("use a .png, .bmp or .jpg name")?;
            files::save(&image, &path, format)?;
            println!("{}", path.display());
            return Ok(());
        }
        let mut app = App::new(x, image, None, true)?;
        app.captured = Some(stamp);
        return app.main_loop();
    }
    let (image, path, error) = match args.file {
        None => (Bitmap::new(640, 400, 0xffffff), None, None),
        Some(path) => match files::load(&path) {
            Ok(image) => (image, Some(path), None),
            // A name that does not exist yet starts a new picture under that name.
            Err(_) if !path.exists() => (Bitmap::new(640, 400, 0xffffff), Some(path), None),
            Err(error) => {
                let text = format!("{} {}: {error}", tr("Tidak dapat membuka", "Cannot open"), path.display());
                (Bitmap::new(640, 400, 0xffffff), None, Some(text))
            }
        },
    };
    let mut app = App::new(X::open()?, image, path, false)?;
    if let Some(text) = error {
        app.message(text)?;
    }
    app.main_loop()
}

fn main() {
    let Some(args) = parse_args(env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    if let Err(error) = start(args) {
        eprintln!("rpaint: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_change_only_their_sides() {
        assert_eq!(resized_to((10, 20), Handle::Right, (41, 999), 400), (10, 20));
        assert_eq!(resized_to((10, 20), Handle::Right, (60, 999), 400), (15, 20));
        assert_eq!(resized_to((10, 20), Handle::Bottom, (999, 7), 100), (10, 7));
        assert_eq!(resized_to((10, 20), Handle::Corner, (-50, 99999), 200), (1, MAX_SIDE as i32));
        assert_eq!(resized_to((10, 20), Handle::Right, (60, 999), 25), (240, 20));
    }

    #[test]
    fn reads_the_command_line() {
        let parse = |s: &str| parse_args(s.split_whitespace().map(Into::into));
        assert_eq!(parse("a.png").unwrap().file, Some("a.png".into()));
        assert!(parse("--screenshot --delay 3").unwrap().shot);
        assert!(parse("--screenshot --window").unwrap().window);
        assert_eq!(parse("--window"), None);
        assert!(parse("--screenshot --area").unwrap().area);
        assert_eq!(parse("--area"), None);
        assert_eq!(parse("--screenshot --area --window"), None);
        assert_eq!(parse("--screenshot --save x.png").unwrap().file, Some("x.png".into()));
        for bad in ["--screenshot x.png", "--save", "--delay 2", "--what", "a b", "--screenshot --delay x"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn parses_prompts_and_snaps_shapes() {
        assert_eq!(parse_size("320x200"), Some((320, 200)));
        assert_eq!(parse_size("0x5"), None);
        assert_eq!(parse_size("3000x5"), None);
        assert_eq!(ruztpi_dialog::parse_hex("#B8143c"), Some(0xb8143c));
        assert_eq!(ruztpi_dialog::parse_hex("12345"), None);
        assert_eq!(constrain((0, 0), (10, 2), true), (10, 0));
        assert_eq!(constrain((0, 0), (8, -7), true), (8, -8));
        assert_eq!(constrain((5, 5), (1, 8), false), (1, 9));
        assert_eq!(Tool::key(u32::from('o')), Some(Tool::Ellipse));
    }
}
