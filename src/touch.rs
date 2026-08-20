//! Raw multitouch input for takeover mode. Riddle owns one gesture here:
//! touching with five fingers requests a clean exit.

use std::io;

use crate::evdev::{self, AxisInfo, InputEvent, Role};

const EV_SYN: u16 = 0;
const SYN_REPORT: u16 = 0;
const EV_ABS: u16 = 3;
const ABS_MT_SLOT: u16 = 47;
const ABS_MT_TRACKING_ID: u16 = 57;
const MAX_TOUCH_SLOTS: usize = 64;

pub struct TouchDevice {
    device: evdev::Device,
    state: TouchState,
}

impl TouchDevice {
    pub fn open() -> io::Result<Self> {
        let (device, slot_axis) = evdev::Device::open_matching(Role::Touch, |fd| {
            let slot_axis = evdev::axis_info(fd, ABS_MT_SLOT)?;
            if !evdev::event_code_supported(fd, EV_ABS, ABS_MT_TRACKING_ID)? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "touch candidate has no tracking-id axis",
                ));
            }
            Ok(slot_axis)
        })?;
        let state = TouchState::new(slot_axis)?;
        eprintln!(
            "riddle: touch {} ({}) slots={}..{} (grabbed: {})",
            device.path(),
            device.name(),
            slot_axis.minimum,
            slot_axis.maximum,
            device.grabbed(),
        );
        Ok(Self { device, state })
    }

    pub fn drain_check_quit(&mut self) -> bool {
        let events = match self.device.drain() {
            Ok(events) => events,
            Err(error) => {
                eprintln!("riddle: touch input read failed: {error}");
                return false;
            }
        };
        let mut quit = false;
        for event in events {
            quit |= self.state.handle(event);
        }
        quit
    }
}

struct TouchState {
    active_slots: Vec<bool>,
    slot_minimum: i32,
    current_slot: Option<usize>,
    quit_sent: bool,
}

impl TouchState {
    fn new(slot_axis: AxisInfo) -> io::Result<Self> {
        let slot_count = slot_axis.span() + 1;
        if slot_count <= 0 || slot_count > MAX_TOUCH_SLOTS as i64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "unsupported touch slot range {}..{}",
                    slot_axis.minimum, slot_axis.maximum
                ),
            ));
        }
        let current_slot = i64::from(slot_axis.value) - i64::from(slot_axis.minimum);
        let current_slot = usize::try_from(current_slot)
            .ok()
            .filter(|&index| index < slot_count as usize);
        Ok(Self {
            active_slots: vec![false; slot_count as usize],
            slot_minimum: slot_axis.minimum,
            current_slot,
            quit_sent: false,
        })
    }

    fn handle(&mut self, event: InputEvent) -> bool {
        match (event.event_type, event.code) {
            (EV_ABS, ABS_MT_SLOT) => {
                let index = i64::from(event.value) - i64::from(self.slot_minimum);
                self.current_slot = usize::try_from(index)
                    .ok()
                    .filter(|&index| index < self.active_slots.len());
            }
            (EV_ABS, ABS_MT_TRACKING_ID) => {
                if let Some(slot) = self
                    .current_slot
                    .and_then(|index| self.active_slots.get_mut(index))
                {
                    *slot = event.value != -1;
                }
            }
            (EV_SYN, SYN_REPORT) => return self.finish_frame(),
            _ => {}
        }
        false
    }

    fn finish_frame(&mut self) -> bool {
        let active = self.active_slots.iter().filter(|&&active| active).count();
        if active == 0 {
            self.quit_sent = false;
        } else if active >= 5 && !self.quit_sent {
            self.quit_sent = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(minimum: i32, maximum: i32, value: i32) -> AxisInfo {
        AxisInfo {
            value,
            minimum,
            maximum,
        }
    }

    fn select(state: &mut TouchState, slot: i32) {
        state.handle(InputEvent::new(EV_ABS, ABS_MT_SLOT, slot));
    }

    fn track(state: &mut TouchState, tracking_id: i32) {
        state.handle(InputEvent::new(EV_ABS, ABS_MT_TRACKING_ID, tracking_id));
    }

    fn report(state: &mut TouchState) -> bool {
        state.handle(InputEvent::new(EV_SYN, SYN_REPORT, 0))
    }

    #[test]
    fn tracks_all_rm2_slots_for_five_finger_exit() {
        let mut state = TouchState::new(axis(0, 31, 0)).unwrap();
        for slot in 0..5 {
            select(&mut state, slot);
            track(&mut state, 100 + slot);
        }
        assert!(report(&mut state));
        assert!(!report(&mut state), "held fingers must emit quit only once");
    }

    #[test]
    fn quit_latch_resets_after_all_fingers_leave() {
        let mut state = TouchState::new(axis(0, 7, 0)).unwrap();
        for slot in 0..5 {
            select(&mut state, slot);
            track(&mut state, slot);
        }
        assert!(report(&mut state));
        for slot in 0..5 {
            select(&mut state, slot);
            track(&mut state, -1);
        }
        assert!(!report(&mut state));
        for slot in 0..5 {
            select(&mut state, slot);
            track(&mut state, slot + 10);
        }
        assert!(report(&mut state));
    }

    #[test]
    fn uses_kernel_current_slot_before_first_slot_event() {
        let mut state = TouchState::new(axis(3, 10, 5)).unwrap();
        track(&mut state, 99);
        assert!(state.active_slots[2]);
    }

    #[test]
    fn rejects_unbounded_slot_ranges() {
        assert!(TouchState::new(axis(0, MAX_TOUCH_SLOTS as i32, 0)).is_err());
    }
}
