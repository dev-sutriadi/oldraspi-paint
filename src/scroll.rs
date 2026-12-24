//! Classic scroll bar, shared origin with rpv.

use crate::draw::{Canvas, Rect, DARK, FACE};

pub const BAR: i32 = 16;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part { Less, More, PageLess, PageMore, Thumb }

/// One scroll bar over `total` pixels of which `page` are visible from `pos`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ScrollBar {
    pub rect: Rect,
    pub vertical: bool,
    pub total: i32,
    pub page: i32,
    pub pos: i32,
}

impl ScrollBar {
    fn length(&self) -> i32 {
        if self.vertical { self.rect.h } else { self.rect.w }
    }

    fn track(&self) -> i32 {
        (self.length() - 2 * BAR).max(0)
    }

    /// Start, measured from the start of the bar, and length of the thumb.
    fn thumb(&self) -> (i32, i32) {
        let track = self.track();
        let len = (i64::from(track) * i64::from(self.page) / i64::from(self.total.max(1))) as i32;
        let len = len.max(8).min(track);
        let range = i64::from((self.total - self.page).max(1));
        (BAR + (i64::from(track - len) * i64::from(self.pos) / range) as i32, len)
    }

    fn along(&self, x: i32, y: i32) -> i32 {
        if self.vertical { y - self.rect.y } else { x - self.rect.x }
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Part> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let at = self.along(x, y);
        let (start, len) = self.thumb();
        Some(match at {
            _ if at < BAR => Part::Less,
            _ if at >= self.length() - BAR => Part::More,
            _ if at < start => Part::PageLess,
            _ if at >= start + len => Part::PageMore,
            _ => Part::Thumb,
        })
    }

    /// Distance between the pointer and the thumb start, kept while dragging.
    pub fn grab(&self, x: i32, y: i32) -> i32 {
        self.along(x, y) - self.thumb().0
    }

    /// Position for a thumb dragged to the pointer.
    pub fn dragged(&self, x: i32, y: i32, grab: i32) -> i32 {
        let room = i64::from((self.track() - self.thumb().1).max(1));
        let at = i64::from(self.along(x, y) - grab - BAR).clamp(0, room);
        (at * i64::from((self.total - self.page).max(0)) / room) as i32
    }

    /// Position after one step of an arrow or of the track.
    pub fn stepped(&self, part: Part, line: i32) -> i32 {
        let page = (self.page - line).max(1);
        let delta = match part {
            Part::Less => -line,
            Part::More => line,
            Part::PageLess => -page,
            Part::PageMore => page,
            Part::Thumb => 0,
        };
        (self.pos + delta).clamp(0, (self.total - self.page).max(0))
    }

    pub fn draw(&self, c: &mut Canvas, pressed: Option<Part>) {
        let r = self.rect;
        c.fill(r, 0xe0e0e0);
        let part = |from: i32, len: i32| {
            if self.vertical { Rect::new(r.x, r.y + from, r.w, len) } else { Rect::new(r.x + from, r.y, len, r.h) }
        };
        let (start, len) = self.thumb();
        for (b, which) in [
            (part(0, BAR), Part::Less),
            (part(self.length() - BAR, BAR), Part::More),
            (part(start, len), Part::Thumb),
        ] {
            c.fill(b, FACE);
            let down = pressed == Some(which) && which != Part::Thumb;
            if down { c.pressed(b) } else { c.raised(b) }
            if which == Part::Thumb {
                continue;
            }
            let push = i32::from(down);
            for i in 0..4 {
                let along = if which == Part::Less { 5 + i } else { 10 - i } + push;
                let across = 7 - i + push;
                c.fill(
                    if self.vertical {
                        Rect::new(b.x + across, b.y + along, 1 + 2 * i, 1)
                    } else {
                        Rect::new(b.x + along, b.y + across, 1, 1 + 2 * i)
                    },
                    DARK,
                );
            }
        }
    }
}

