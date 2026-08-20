//! Raw evdev pen input: the full digitizer, bypassing Qt's filtered view.
//! Gives us normalized pressure, hover, and the eraser tip at the hardware
//! event rate.

use std::io;

use crate::device::{PenOrientation, Profile};
use crate::evdev::{self, AxisInfo, InputEvent, Role};

pub const MAX_PRESSURE: i32 = 4096;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_PRESSURE: u16 = 24;
const BTN_TOOL_PEN: u16 = 320;
const BTN_TOOL_RUBBER: u16 = 321;
const BTN_TOUCH: u16 = 330;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Eraser,
}

#[derive(Debug, Clone, Copy)]
pub struct PenSample {
    pub x: i32,
    pub y: i32,
    /// Normalized to 0..=4096 on every supported digitizer.
    pub pressure: i32,
    pub tool: Tool,
    pub touching: bool,
}

pub struct PenDevice {
    device: evdev::Device,
    state: PenState,
}

impl PenDevice {
    pub fn open(profile: Profile) -> io::Result<Self> {
        let (device, (x_axis, y_axis, pressure_axis)) =
            evdev::Device::open_matching(Role::Pen, |fd| {
                Ok((
                    evdev::axis_info(fd, ABS_X)?,
                    evdev::axis_info(fd, ABS_Y)?,
                    evdev::axis_info(fd, ABS_PRESSURE)?,
                ))
            })?;
        let transform = PenTransform::new(profile, x_axis, y_axis);
        eprintln!(
            "riddle: pen {} ({}) axes x={}..{} y={}..{} pressure={}..{} transform={} (grabbed: {})",
            device.path(),
            device.name(),
            x_axis.minimum,
            x_axis.maximum,
            y_axis.minimum,
            y_axis.maximum,
            pressure_axis.minimum,
            pressure_axis.maximum,
            profile.pen_orientation().name(),
            device.grabbed(),
        );
        Ok(Self {
            state: PenState::new(transform, pressure_axis),
            device,
        })
    }

    pub fn drain(&mut self) -> Vec<PenSample> {
        let events = match self.device.drain() {
            Ok(events) => events,
            Err(error) => {
                eprintln!("riddle: pen input read failed: {error}");
                return Vec::new();
            }
        };
        let mut output = Vec::new();
        for event in events {
            self.state.handle(event, &mut output);
        }
        output
    }
}

#[derive(Clone, Copy)]
struct PenTransform {
    screen_width: i32,
    screen_height: i32,
    orientation: PenOrientation,
    x_axis: AxisInfo,
    y_axis: AxisInfo,
}

impl PenTransform {
    fn new(profile: Profile, x_axis: AxisInfo, y_axis: AxisInfo) -> Self {
        let screen = profile.screen();
        let (screen_width, screen_height) = (screen.w, screen.h);
        Self {
            screen_width: screen_width as i32,
            screen_height: screen_height as i32,
            orientation: profile.pen_orientation(),
            x_axis,
            y_axis,
        }
    }

    fn map(self, raw_x: i32, raw_y: i32) -> (i32, i32) {
        match self.orientation {
            PenOrientation::Direct => (
                map_axis(raw_x, self.x_axis, self.screen_width, false),
                map_axis(raw_y, self.y_axis, self.screen_height, false),
            ),
            PenOrientation::Rotate270 => (
                map_axis(raw_y, self.y_axis, self.screen_width, false),
                map_axis(raw_x, self.x_axis, self.screen_height, true),
            ),
        }
    }
}

struct PenState {
    transform: PenTransform,
    pressure_axis: AxisInfo,
    raw_x: i32,
    raw_y: i32,
    raw_pressure: i32,
    tool: Tool,
    touching: bool,
    dirty: bool,
}

impl PenState {
    fn new(transform: PenTransform, pressure_axis: AxisInfo) -> Self {
        Self {
            transform,
            pressure_axis,
            raw_x: transform.x_axis.value,
            raw_y: transform.y_axis.value,
            raw_pressure: pressure_axis.value,
            tool: Tool::Pen,
            touching: false,
            dirty: false,
        }
    }

    fn handle(&mut self, event: InputEvent, output: &mut Vec<PenSample>) {
        match (event.event_type, event.code) {
            (EV_ABS, ABS_X) => {
                self.raw_x = event.value;
                self.dirty = true;
            }
            (EV_ABS, ABS_Y) => {
                self.raw_y = event.value;
                self.dirty = true;
            }
            (EV_ABS, ABS_PRESSURE) => {
                self.raw_pressure = event.value;
                self.dirty = true;
            }
            (EV_KEY, BTN_TOOL_PEN) if event.value == 1 => {
                self.tool = Tool::Pen;
                self.dirty = true;
            }
            (EV_KEY, BTN_TOOL_RUBBER) if event.value == 1 => {
                self.tool = Tool::Eraser;
                self.dirty = true;
            }
            (EV_KEY, BTN_TOUCH) => {
                self.touching = event.value == 1;
                self.dirty = true;
            }
            (EV_SYN, SYN_REPORT) if self.dirty => {
                self.dirty = false;
                let (x, y) = self.transform.map(self.raw_x, self.raw_y);
                output.push(PenSample {
                    x,
                    y,
                    pressure: normalize_pressure(self.raw_pressure, self.pressure_axis),
                    tool: self.tool,
                    touching: self.touching,
                });
            }
            _ => {}
        }
    }
}

fn map_axis(value: i32, axis: AxisInfo, extent: i32, invert: bool) -> i32 {
    let mut offset = i64::from(axis.clamp(value)) - i64::from(axis.minimum);
    if invert {
        offset = axis.span() - offset;
    }
    (offset * i64::from(extent - 1) / axis.span()) as i32
}

fn normalize_pressure(value: i32, axis: AxisInfo) -> i32 {
    let offset = i64::from(axis.clamp(value)) - i64::from(axis.minimum);
    (offset * i64::from(MAX_PRESSURE) / axis.span()) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(minimum: i32, maximum: i32) -> AxisInfo {
        AxisInfo {
            value: minimum,
            minimum,
            maximum,
        }
    }

    #[test]
    fn maps_paper_pro_pen_directly() {
        let transform = PenTransform::new(Profile::PAPER_PRO, axis(0, 11180), axis(0, 15340));
        assert_eq!(transform.map(0, 0), (0, 0));
        assert_eq!(transform.map(11180, 15340), (1619, 2159));
        assert_eq!(transform.map(-1, 20000), (0, 2159));
    }

    #[test]
    fn maps_rm2_pen_with_rotate_270_transform() {
        let transform = PenTransform::new(Profile::REMARKABLE_2, axis(0, 20966), axis(0, 15725));
        assert_eq!(transform.map(0, 0), (0, 1871));
        assert_eq!(transform.map(20966, 15725), (1403, 0));
        assert_eq!(transform.map(0, 15725), (1403, 1871));
        assert_eq!(transform.map(20966, 0), (0, 0));
    }

    #[test]
    fn emits_normalized_rm2_sample_on_syn_report() {
        let transform = PenTransform::new(Profile::REMARKABLE_2, axis(0, 20966), axis(0, 15725));
        let mut state = PenState::new(transform, axis(0, 4095));
        let mut output = Vec::new();
        for event in [
            InputEvent::new(EV_ABS, ABS_X, 20966),
            InputEvent::new(EV_ABS, ABS_Y, 15725),
            InputEvent::new(EV_ABS, ABS_PRESSURE, 4095),
            InputEvent::new(EV_KEY, BTN_TOOL_RUBBER, 1),
            InputEvent::new(EV_KEY, BTN_TOUCH, 1),
            InputEvent::new(EV_SYN, SYN_REPORT, 0),
        ] {
            state.handle(event, &mut output);
        }
        assert_eq!(output.len(), 1);
        let sample = output[0];
        assert_eq!((sample.x, sample.y), (1403, 0));
        assert_eq!(sample.pressure, MAX_PRESSURE);
        assert_eq!(sample.tool, Tool::Eraser);
        assert!(sample.touching);
    }
}
