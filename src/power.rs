//! Power button, for takeover mode. The device is GRABBED so logind doesn't
//! also act on the press: the diary draws its sleep page first, then triggers
//! the suspend itself. If the grab fails, the explicit request also recovers
//! from a logind attempt blocked by the panel supervisor's wake lock.

use std::io;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::evdev::{self, InputEvent, Role};

const EV_KEY: u16 = 1;
const KEY_POWER: u16 = 116;
const WAKE_GRACE: Duration = Duration::from_secs(3);
const SUSPEND_COUNT_POLL: Duration = Duration::from_secs(1);
const PANEL_SETTLE: Duration = Duration::from_millis(800);
const SUSPEND_WAIT: Duration = Duration::from_secs(6);
const SUSPEND_POLL: Duration = Duration::from_millis(400);
const SUSPEND_ATTEMPTS: u32 = 8;

struct SupervisorWakeLock {
    lock_path: PathBuf,
    tag: String,
}

impl SupervisorWakeLock {
    fn release_from_environment() -> io::Result<Option<Self>> {
        let Ok(tag) = std::env::var("QUILL_PANEL_WAKE_TAG") else {
            return Ok(None);
        };
        if tag.is_empty()
            || tag.len() > 64
            || !tag
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid panel wake-lock tag",
            ));
        }
        let lock_path = std::env::var_os("QUILL_PANEL_WAKE_LOCK")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("panel supervisor omitted its wake-lock path"))?;
        let unlock_path = std::env::var_os("QUILL_PANEL_WAKE_UNLOCK")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("panel supervisor omitted its wake-unlock path"))?;
        write_wake_control(&unlock_path, &tag)?;
        Ok(Some(Self { lock_path, tag }))
    }
}

impl Drop for SupervisorWakeLock {
    fn drop(&mut self) {
        if let Err(error) = write_wake_control(&self.lock_path, &self.tag) {
            eprintln!("riddle: could not re-acquire the panel wake lock: {error}");
        }
    }
}

fn write_wake_control(path: &Path, tag: &str) -> io::Result<()> {
    let mut control = std::fs::OpenOptions::new().write(true).open(path)?;
    control.write_all(format!("{tag}\n").as_bytes())
}

struct PowerButton {
    device: evdev::Device,
}

impl PowerButton {
    pub fn open() -> io::Result<Self> {
        let (device, ()) = evdev::Device::open_matching(Role::Power, |fd| {
            if evdev::event_code_supported(fd, EV_KEY, KEY_POWER)? {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "input device has no power key",
                ))
            }
        })?;
        let grabbed = device.grabbed();
        eprintln!(
            "riddle: power button {} ({}) (grabbed: {grabbed})",
            device.path(),
            device.name(),
        );
        Ok(Self { device })
    }

    /// True if a power-key press (value 1) was seen since the last drain.
    pub fn drain_pressed(&mut self) -> bool {
        match self.device.drain() {
            Ok(events) => contains_power_press(&events),
            Err(error) => {
                eprintln!("riddle: power input read failed: {error}");
                false
            }
        }
    }
}

pub struct PowerController {
    button: PowerButton,
    grace_until: Instant,
    observed_suspend_count: u64,
    suspend_count_poll: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SleepRequest {
    baseline: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepOutcome {
    Woke,
    Terminated,
}

impl PowerController {
    pub fn open() -> io::Result<Self> {
        let button = PowerButton::open()?;
        let now = Instant::now();
        Ok(Self {
            button,
            grace_until: now,
            observed_suspend_count: suspend_count(),
            suspend_count_poll: now,
        })
    }

    /// Drain the power button and snapshot the last observed suspend count
    /// before the caller draws the sleep card.
    pub fn poll_sleep(&mut self) -> Option<SleepRequest> {
        let pressed = self.button.drain_pressed();
        let now = Instant::now();
        if pressed && now >= self.grace_until {
            return Some(SleepRequest {
                baseline: self.observed_suspend_count,
            });
        }
        if self.suspend_count_poll.elapsed() >= SUSPEND_COUNT_POLL {
            self.observed_suspend_count = suspend_count();
            self.suspend_count_poll = now;
        }
        None
    }

    /// Wait for the panel refresh to settle, then suspend until the kernel
    /// confirms success, termination is requested, or the retry budget expires.
    pub fn sleep(
        &mut self,
        request: SleepRequest,
        termination: &mut crate::termination::Termination,
    ) -> SleepOutcome {
        std::thread::sleep(PANEL_SETTLE);
        if termination.requested() {
            return SleepOutcome::Terminated;
        }
        let _wake_lock = match SupervisorWakeLock::release_from_environment() {
            Ok(wake_lock) => wake_lock,
            Err(error) => {
                eprintln!("riddle: cannot release the panel wake lock for suspend: {error}");
                return SleepOutcome::Woke;
            }
        };

        for attempt in 1..=SUSPEND_ATTEMPTS {
            if termination.requested() {
                return SleepOutcome::Terminated;
            }
            if suspend_count() > request.baseline {
                return SleepOutcome::Woke;
            }
            let mut command = crate::termination::command("systemctl");
            command.arg("suspend");
            let _ = command.status();

            match wait_for_suspend(request.baseline, termination) {
                WaitOutcome::Resumed => return SleepOutcome::Woke,
                WaitOutcome::Terminated => return SleepOutcome::Terminated,
                WaitOutcome::TimedOut => {}
            }
            if attempt == SUSPEND_ATTEMPTS {
                eprintln!("riddle: suspend never happened ({attempt} tries); waking the page");
                return SleepOutcome::Woke;
            }
            eprintln!("riddle: suspend aborted (EPD discharge timer), retrying");
        }

        SleepOutcome::Woke
    }

    /// Reset the wake-button guard and baseline after the caller restores the
    /// page, then start Wi-Fi recovery in the background.
    pub fn finish_sleep(&mut self) {
        wifi_heal();
        self.button.drain_pressed();
        let now = Instant::now();
        self.grace_until = now + WAKE_GRACE;
        self.observed_suspend_count = suspend_count();
        self.suspend_count_poll = now;
    }
}

enum WaitOutcome {
    Resumed,
    TimedOut,
    Terminated,
}

fn wait_for_suspend(
    baseline: u64,
    termination: &mut crate::termination::Termination,
) -> WaitOutcome {
    let started = Instant::now();
    while started.elapsed() < SUSPEND_WAIT {
        if termination.requested() {
            return WaitOutcome::Terminated;
        }
        if suspend_count() > baseline {
            return WaitOutcome::Resumed;
        }
        std::thread::sleep(SUSPEND_POLL);
    }
    WaitOutcome::TimedOut
}

fn contains_power_press(events: &[InputEvent]) -> bool {
    events
        .iter()
        .any(|event| event.event_type == EV_KEY && event.code == KEY_POWER && event.value == 1)
}

/// The kernel's successful-suspend counter — the authoritative "we slept"
/// signal. (Clock heuristics fail here: on this kernel CLOCK_MONOTONIC keeps
/// advancing across deep sleep, verified on-device.)
fn suspend_count() -> u64 {
    std::fs::read_to_string("/sys/power/suspend_stats/success")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// After resume, Wi-Fi is often stranded: wpa_supplicant fails a few attempts
/// while the radio settles and marks the network TEMP-DISABLED, and with
/// xochitl stopped nobody clears it. Nudge it back, detached, best-effort.
fn wifi_heal() {
    let script = "for i in 1 2 3 4 5 6 7 8 9 10; do \
        state=$(wpa_cli -i wlan0 status 2>/dev/null | grep ^wpa_state | cut -d= -f2); \
        [ \"$state\" = COMPLETED ] && exit 0; \
        wpa_cli -i wlan0 enable_network all >/dev/null 2>&1; \
        wpa_cli -i wlan0 reassociate >/dev/null 2>&1; \
        sleep 3; \
        done";
    let mut command = crate::termination::command("sh");
    command
        .arg("-c")
        .arg(script)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                if let Err(error) = child.wait() {
                    eprintln!("riddle: could not reap Wi-Fi recovery process: {error}");
                }
            });
        }
        Err(error) => eprintln!("riddle: could not start Wi-Fi recovery: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_only_power_key_down() {
        assert!(contains_power_press(&[
            InputEvent::new(EV_KEY, KEY_POWER, 0),
            InputEvent::new(EV_KEY, KEY_POWER, 1),
        ]));
        assert!(!contains_power_press(&[
            InputEvent::new(EV_KEY, KEY_POWER, 0),
            InputEvent::new(EV_KEY, KEY_POWER, 2),
            InputEvent::new(EV_KEY, 30, 1),
        ]));
    }

    #[test]
    fn wake_lock_guard_reacquires_after_release() {
        let dir =
            std::env::temp_dir().join(format!("riddle-wake-lock-test-{}", std::process::id()));
        let lock = dir.join("wake-lock");
        let unlock = dir.join("wake-unlock");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&lock, []).unwrap();
        std::fs::write(&unlock, []).unwrap();

        write_wake_control(&unlock, "quill-panel-supervisor").unwrap();
        {
            let _guard = SupervisorWakeLock {
                lock_path: lock.clone(),
                tag: "quill-panel-supervisor".into(),
            };
        }

        assert_eq!(
            std::fs::read_to_string(&unlock).unwrap(),
            "quill-panel-supervisor\n"
        );
        assert_eq!(
            std::fs::read_to_string(&lock).unwrap(),
            "quill-panel-supervisor\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
