//! Choosing a rectangle of a screenshot by dragging over it, full screen.

use crate::{
    doc::{intersect, span, Bitmap},
    draw::{Canvas, Rect},
    x::{Res, X},
};
use std::{thread, time::Duration};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, Event},
    CURRENT_TIME,
};

const ESCAPE: u32 = 0xff1b;
/// The cross hair of the standard cursor font.
const CROSSHAIR: u16 = 34;
/// Attempts to grab, while the keys that started us may still be down.
const TRIES: u32 = 60;

/// Shows `image`, which covers the screen, and waits for a drag over it.
/// `None` when the user cancels.
pub fn select(x: &X, image: &Bitmap) -> Res<Option<Rect>> {
    let c = &x.conn;
    let mut canvas = Canvas::new(image.w, image.h);
    canvas.px.copy_from_slice(&image.px);

    let (font, cursor) = (c.generate_id()?, c.generate_id()?);
    c.open_font(font, b"cursor")?;
    c.create_glyph_cursor(cursor, font, font, CROSSHAIR, CROSSHAIR + 1, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
    c.close_font(font)?;
    let win = c.generate_id()?;
    // Outside the window manager's control, and without a background that would flash.
    c.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT, win, x.root, 0, 0, image.w as u16, image.h as u16, 0,
        WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().override_redirect(1).cursor(cursor).event_mask(
            EventMask::EXPOSURE | EventMask::KEY_PRESS | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
        ),
    )?;
    c.map_window(win)?;
    grab(x, win, cursor)?;

    let result = drag(x, win, image, &mut canvas);
    c.ungrab_pointer(CURRENT_TIME)?;
    c.ungrab_keyboard(CURRENT_TIME)?;
    c.destroy_window(win)?;
    c.free_cursor(cursor)?;
    c.flush()?;
    result
}

/// Takes the pointer and, if it can, the keyboard.
fn grab(x: &X, win: Window, cursor: Cursor) -> Res<()> {
    let c = &x.conn;
    let (mut pointer, mut keyboard) = (false, false);
    for _ in 0..TRIES {
        if !pointer {
            let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
            let reply = c.grab_pointer(
                false, win, mask, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, cursor, CURRENT_TIME,
            )?;
            pointer = reply.reply()?.status == GrabStatus::SUCCESS;
        }
        if !keyboard {
            let reply = c.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
            keyboard = reply.reply()?.status == GrabStatus::SUCCESS;
        }
        if pointer && keyboard {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    // Without the keyboard the right button still cancels.
    if !pointer {
        return Err("cannot take the pointer: another program holds it".into());
    }
    Ok(())
}

fn drag(x: &X, win: Window, image: &Bitmap, canvas: &mut Canvas) -> Res<Option<Rect>> {
    let screen = image.rect();
    let inside = |px: i16, py: i16| {
        (i32::from(px).clamp(0, image.w - 1), i32::from(py).clamp(0, image.h - 1))
    };
    let mut from = None;
    let mut shown: Option<Rect> = None;
    let mut next = None;
    loop {
        let event = match next.take() {
            Some(event) => event,
            None => x.conn.wait_for_event()?,
        };
        match event {
            Event::Expose(e) if e.window == win => {
                let part = Rect::new(e.x.into(), e.y.into(), e.width.into(), e.height.into());
                let part = intersect(part, screen);
                if part.w > 0 && part.h > 0 {
                    x.put(win, canvas, part)?;
                }
            }
            Event::KeyPress(e) if x.symbol(&e) == ESCAPE => return Ok(None),
            Event::ButtonPress(e) if e.detail == 3 => return Ok(None),
            Event::ButtonPress(e) if e.detail == 1 => from = Some(inside(e.event_x, e.event_y)),
            Event::ButtonRelease(e) if e.detail == 1 => {
                if let Some(from) = from.take() {
                    let chosen = span(from, inside(e.event_x, e.event_y));
                    // A click without a drag chooses nothing; try again.
                    if chosen.w > 1 && chosen.h > 1 {
                        return Ok(Some(chosen));
                    }
                }
            }
            Event::MotionNotify(e) => {
                // Only the newest position matters; a slow machine would lag behind the rest.
                let mut at = inside(e.event_x, e.event_y);
                while let Some(event) = x.conn.poll_for_event()? {
                    match event {
                        Event::MotionNotify(e) => at = inside(e.event_x, e.event_y),
                        other => {
                            next = Some(other);
                            break;
                        }
                    }
                }
                let Some(from) = from else { continue };
                let new = span(from, at);
                if shown != Some(new) {
                    // Only the outlines are sent: the picture inside them stays as it is.
                    if let Some(old) = shown {
                        for side in sides(old) {
                            restore(canvas, image, side);
                            x.put(win, canvas, side)?;
                        }
                    }
                    for side in sides(new) {
                        dash(canvas, side);
                        x.put(win, canvas, side)?;
                    }
                    shown = Some(new);
                }
            }
            _ => {}
        }
        x.conn.flush()?;
    }
}

/// The top, bottom, left and right edges of `r`, one pixel thick.
fn sides(r: Rect) -> [Rect; 4] {
    [
        Rect::new(r.x, r.y, r.w, 1),
        Rect::new(r.x, r.y + r.h - 1, r.w, 1),
        Rect::new(r.x, r.y, 1, r.h),
        Rect::new(r.x + r.w - 1, r.y, 1, r.h),
    ]
}

fn restore(canvas: &mut Canvas, image: &Bitmap, r: Rect) {
    for y in r.y..r.y + r.h {
        let at = (y * image.w + r.x) as usize;
        canvas.px[at..at + r.w as usize].copy_from_slice(&image.px[at..at + r.w as usize]);
    }
}

/// Black and white dashes, visible on any background.
fn dash(canvas: &mut Canvas, r: Rect) {
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            canvas.px[(y * canvas.w + x) as usize] = if (x + y) / 4 % 2 == 0 { 0 } else { 0xffffff };
        }
    }
}
