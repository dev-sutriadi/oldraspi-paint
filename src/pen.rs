//! A drawing tablet's pen, read through XInput 2.
//!
//! With a tablet there, the main window takes its pointer from XInput, where one sample
//! carries both the position and the pressure. It is handed on as an ordinary button or
//! motion event, so the rest of the program does not care. Without a tablet nothing changes.

use crate::x::{Res, X};
use x11rb::protocol::{
    xinput::{self, ConnectionExt as _, DeviceClassData, XIEventMask},
    xproto::{ButtonPressEvent, ConnectionExt as _, KeyButMask, MotionNotifyEvent, Window},
    Event,
};

/// The device numbers that stand for "every device" and "every master device".
const ALL: u16 = 0;
const ALL_MASTERS: u16 = 1;

/// A device with a pressure axis, and the pressure it last reported.
struct Tablet {
    id: u16,
    axis: u16,
    range: (f64, f64),
    pressure: f32,
}

#[derive(Default)]
pub struct Pen {
    tablets: Vec<Tablet>,
    /// The tablet that moved the pointer last; none after a mouse did.
    active: Option<usize>,
    window: Window,
}

impl Pen {
    /// Looks for tablets and keeps watching for one being plugged in.
    /// Without XInput 2 there is simply no pressure.
    pub fn open(x: &X, window: Window) -> Pen {
        let mut pen = Pen { window, ..Pen::default() };
        let version = x.conn.xinput_xi_query_version(2, 1).ok().and_then(|c| c.reply().ok());
        if version.is_some_and(|v| v.major_version >= 2) {
            let _ = select(x, x.root, ALL, XIEventMask::HIERARCHY.into());
            let _ = pen.scan(x);
        }
        pen
    }

    /// Whether a pen with pressure is connected.
    pub fn connected(&self) -> bool {
        !self.tablets.is_empty()
    }

    fn scan(&mut self, x: &X) -> Res<()> {
        let label = x.conn.intern_atom(false, b"Abs Pressure")?.reply()?.atom;
        let devices = x.conn.xinput_xi_query_device(ALL)?.reply()?;
        self.active = None;
        self.tablets.clear();
        for device in devices.infos {
            for class in device.classes {
                let DeviceClassData::Valuator(v) = class.data else { continue };
                let range = (number(v.min), number(v.max));
                // Master devices repeat what the tablet behind them says.
                let slave = device.type_ == xinput::DeviceType::SLAVE_POINTER;
                if slave && v.label == label && range.1 > range.0 {
                    self.tablets.push(Tablet { id: device.deviceid, axis: v.number, range, pressure: 0.0 });
                }
            }
        }
        // Only with a tablet there; a mouse alone keeps the core events.
        let mask = if self.tablets.is_empty() {
            0
        } else {
            u32::from(XIEventMask::BUTTON_PRESS | XIEventMask::BUTTON_RELEASE | XIEventMask::MOTION)
        };
        select(x, self.window, ALL_MASTERS, mask)
    }

    /// Takes in an event and returns what the program should see of it.
    pub fn translate(&mut self, x: &X, event: Event) -> Option<Event> {
        match event {
            Event::XinputMotion(e) => {
                self.sample(e.sourceid, &e.valuator_mask, &e.axisvalues);
                Some(Event::MotionNotify(MotionNotifyEvent {
                    response_type: x11rb::protocol::xproto::MOTION_NOTIFY_EVENT,
                    time: e.time,
                    root: e.root,
                    event: e.event,
                    event_x: (e.event_x >> 16) as i16,
                    event_y: (e.event_y >> 16) as i16,
                    state: state(e.mods.effective),
                    same_screen: true,
                    ..Default::default()
                }))
            }
            Event::XinputButtonPress(ref e) | Event::XinputButtonRelease(ref e) => {
                self.sample(e.sourceid, &e.valuator_mask, &e.axisvalues);
                let press = matches!(event, Event::XinputButtonPress(_));
                let core = ButtonPressEvent {
                    response_type: if press {
                        x11rb::protocol::xproto::BUTTON_PRESS_EVENT
                    } else {
                        x11rb::protocol::xproto::BUTTON_RELEASE_EVENT
                    },
                    detail: e.detail as u8,
                    time: e.time,
                    root: e.root,
                    event: e.event,
                    event_x: (e.event_x >> 16) as i16,
                    event_y: (e.event_y >> 16) as i16,
                    state: state(e.mods.effective),
                    same_screen: true,
                    ..Default::default()
                };
                Some(if press { Event::ButtonPress(core) } else { Event::ButtonRelease(core) })
            }
            Event::XinputHierarchy(_) => {
                let _ = self.scan(x);
                None
            }
            other => Some(other),
        }
    }

    fn sample(&mut self, source: u16, mask: &[u32], values: &[xinput::Fp3232]) {
        self.active = self.tablets.iter().position(|t| t.id == source);
        if let Some(tablet) = self.active.map(|i| &mut self.tablets[i]) {
            // Only the axes that changed are sent.
            if let Some(raw) = axis(mask, values, tablet.axis) {
                tablet.pressure = level(raw, tablet.range);
            }
        }
    }

    /// The stroke width for a chosen `size`: from one pixel with a light touch to all
    /// of it with a firm one. A mouse always gets the whole size.
    pub fn width(&self, size: i32) -> i32 {
        self.active.map_or(size, |i| scaled(size, self.tablets[i].pressure))
    }
}

fn select(x: &X, window: Window, device: u16, mask: u32) -> Res<()> {
    let mask = xinput::EventMask { deviceid: device, mask: vec![mask.into()] };
    x.conn.xinput_xi_select_events(window, &[mask])?;
    Ok(())
}

/// The modifier keys of an XInput event, as core events report them.
fn state(mods: u32) -> KeyButMask {
    KeyButMask::from(mods as u16)
}

fn number(v: xinput::Fp3232) -> f64 {
    f64::from(v.integral) + f64::from(v.frac) / 4_294_967_296.0
}

/// The value of axis `number`: `values` holds one entry for every bit set in `mask`.
fn axis(mask: &[u32], values: &[xinput::Fp3232], index: u16) -> Option<f64> {
    let (word, bit) = (usize::from(index / 32), u32::from(index % 32));
    let set = *mask.get(word)?;
    if set & (1 << bit) == 0 {
        return None;
    }
    let before: u32 = mask[..word].iter().map(|w| w.count_ones()).sum::<u32>()
        + (set & ((1 << bit) - 1)).count_ones();
    values.get(before as usize).map(|&v| number(v))
}

fn level(raw: f64, (min, max): (f64, f64)) -> f32 {
    (((raw - min) / (max - min)).clamp(0.0, 1.0)) as f32
}

fn scaled(size: i32, pressure: f32) -> i32 {
    1 + ((size - 1) as f32 * pressure).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_pressure_of_the_tablet_in_use() {
        let v = |integral| xinput::Fp3232 { integral, frac: 0 };
        let tablet = Tablet { id: 9, axis: 2, range: (0.0, 1000.0), pressure: 0.0 };
        let mut pen = Pen { tablets: vec![tablet], ..Pen::default() };
        pen.sample(9, &[0b100], &[v(500)]);
        assert_eq!(pen.width(9), 5);
        // No pressure in the sample keeps the last one; another device is a mouse.
        pen.sample(9, &[0b001], &[v(3)]);
        assert_eq!(pen.width(9), 5);
        pen.sample(4, &[], &[]);
        assert_eq!(pen.width(9), 9);
    }

    #[test]
    fn reads_pressure_and_scales_the_width() {
        let v = |integral| xinput::Fp3232 { integral, frac: 0 };
        // Axes 0, 1 and 2 are set, and 33.
        let (mask, values) = ([0b111, 0b10], [v(10), v(20), v(4096), v(7)]);
        assert_eq!(axis(&mask, &values, 2), Some(4096.0));
        assert_eq!(axis(&mask, &values, 33), Some(7.0));
        assert_eq!(axis(&mask, &values, 3), None);
        assert_eq!(axis(&mask, &values, 64), None);
        assert_eq!(level(4096.0, (0.0, 8192.0)), 0.5);
        assert_eq!(level(-1.0, (0.0, 8192.0)), 0.0);
        assert_eq!((scaled(8, 0.0), scaled(8, 0.5), scaled(8, 1.0), scaled(1, 0.3)), (1, 5, 8, 1));
    }
}
