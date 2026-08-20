use std::ffi::CString;
use std::io;
use std::os::fd::RawFd;

const EVENT_DEVICE_LIMIT: usize = 64;
const EVIOCGRAB: libc::c_ulong = 0x40044590;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Pen,
    Power,
    Touch,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Pen => "pen",
            Self::Power => "power",
            Self::Touch => "touch",
        }
    }
}

pub fn name_matches(name: &str, role: Role) -> bool {
    let name = name.to_ascii_lowercase();
    match role {
        Role::Pen => {
            name.contains("marker") || name.contains("wacom") || name.contains("digitizer")
        }
        Role::Power => {
            name.contains("powerkey") || name.contains("power key") || name.contains("power button")
        }
        Role::Touch => name.contains("touch") || name.contains("_mt"),
    }
}

pub struct Device {
    fd: RawFd,
    path: String,
    name: String,
    grabbed: bool,
}

impl Device {
    pub fn open_matching<T>(
        role: Role,
        mut validate: impl FnMut(RawFd) -> io::Result<T>,
    ) -> io::Result<(Self, T)> {
        let mut last_candidate_error = None;
        for index in 0..EVENT_DEVICE_LIMIT {
            let name_path = format!("/sys/class/input/event{index}/device/name");
            let Ok(name) = std::fs::read_to_string(name_path) else {
                continue;
            };
            let name = name.trim().to_owned();
            if !name_matches(&name, role) {
                continue;
            }

            let path = format!("/dev/input/event{index}");
            let path_c = CString::new(path.as_str()).map_err(io::Error::other)?;
            let fd = unsafe {
                libc::open(
                    path_c.as_ptr(),
                    libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                last_candidate_error = Some(io::Error::last_os_error());
                continue;
            }
            let metadata = match validate(fd) {
                Ok(metadata) => metadata,
                Err(error) => {
                    unsafe { libc::close(fd) };
                    last_candidate_error = Some(error);
                    continue;
                }
            };
            let grabbed = unsafe { libc::ioctl(fd, EVIOCGRAB, 1i32) } == 0;
            return Ok((
                Self {
                    fd,
                    path,
                    name,
                    grabbed,
                },
                metadata,
            ));
        }

        Err(last_candidate_error.unwrap_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no {} input device found", role.name()),
            )
        }))
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn grabbed(&self) -> bool {
        self.grabbed
    }

    pub fn drain(&self) -> io::Result<Vec<InputEvent>> {
        let mut output = Vec::new();
        let mut events = [InputEvent::default(); 64];
        loop {
            let bytes = unsafe {
                libc::read(
                    self.fd,
                    events.as_mut_ptr().cast::<libc::c_void>(),
                    std::mem::size_of_val(&events),
                )
            };
            if bytes == 0 {
                return Ok(output);
            }
            if bytes < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                if error.kind() == io::ErrorKind::WouldBlock {
                    return Ok(output);
                }
                return Err(error);
            }

            let bytes = bytes as usize;
            let event_size = std::mem::size_of::<InputEvent>();
            if !bytes.is_multiple_of(event_size) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("evdev returned {bytes} bytes for {event_size}-byte events"),
                ));
            }
            output.extend_from_slice(&events[..bytes / event_size]);
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            if self.grabbed {
                libc::ioctl(self.fd, EVIOCGRAB, 0i32);
            }
            libc::close(self.fd);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputEvent {
    seconds: libc::c_long,
    microseconds: libc::c_long,
    pub event_type: u16,
    pub code: u16,
    pub value: i32,
}

#[cfg(all(target_os = "linux", target_pointer_width = "32"))]
const _: [(); 16] = [(); std::mem::size_of::<InputEvent>()];

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
const _: [(); 24] = [(); std::mem::size_of::<InputEvent>()];

impl InputEvent {
    #[cfg(test)]
    pub const fn new(event_type: u16, code: u16, value: i32) -> Self {
        Self {
            seconds: 0,
            microseconds: 0,
            event_type,
            code,
            value,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxisInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
}

impl AxisInfo {
    pub fn span(self) -> i64 {
        i64::from(self.maximum) - i64::from(self.minimum)
    }

    pub fn clamp(self, value: i32) -> i32 {
        value.clamp(self.minimum, self.maximum)
    }
}

pub fn axis_info(fd: RawFd, axis: u16) -> io::Result<AxisInfo> {
    let mut raw = InputAbsInfo::default();
    let result = unsafe { libc::ioctl(fd, eviocgabs(axis), &mut raw) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    if raw.maximum <= raw.minimum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "invalid evdev axis {axis} range {}..{}",
                raw.minimum, raw.maximum
            ),
        ));
    }
    Ok(AxisInfo {
        value: raw.value,
        minimum: raw.minimum,
        maximum: raw.maximum,
    })
}

pub fn event_code_supported(fd: RawFd, event_type: u16, code: u16) -> io::Result<bool> {
    const CAPABILITY_BYTES: usize = 128;
    let mut capabilities = [0u8; CAPABILITY_BYTES];
    let result = unsafe {
        libc::ioctl(
            fd,
            eviocgbit(event_type, CAPABILITY_BYTES),
            capabilities.as_mut_ptr(),
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    let byte = usize::from(code / 8);
    Ok(byte < capabilities.len() && capabilities[byte] & (1 << (code % 8)) != 0)
}

const fn eviocgabs(axis: u16) -> libc::c_ulong {
    const IOC_READ: libc::c_ulong = 2;
    const IOC_DIR_SHIFT: libc::c_ulong = 30;
    const IOC_SIZE_SHIFT: libc::c_ulong = 16;
    const IOC_TYPE_SHIFT: libc::c_ulong = 8;

    (IOC_READ << IOC_DIR_SHIFT)
        | ((std::mem::size_of::<InputAbsInfo>() as libc::c_ulong) << IOC_SIZE_SHIFT)
        | ((b'E' as libc::c_ulong) << IOC_TYPE_SHIFT)
        | (0x40 + axis as libc::c_ulong)
}

const fn eviocgbit(event_type: u16, bytes: usize) -> libc::c_ulong {
    const IOC_READ: libc::c_ulong = 2;
    const IOC_DIR_SHIFT: libc::c_ulong = 30;
    const IOC_SIZE_SHIFT: libc::c_ulong = 16;
    const IOC_TYPE_SHIFT: libc::c_ulong = 8;

    (IOC_READ << IOC_DIR_SHIFT)
        | ((bytes as libc::c_ulong) << IOC_SIZE_SHIFT)
        | ((b'E' as libc::c_ulong) << IOC_TYPE_SHIFT)
        | (0x20 + event_type as libc::c_ulong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_known_device_names() {
        assert!(name_matches("Wacom I2C Digitizer", Role::Pen));
        assert!(name_matches("Elan marker input", Role::Pen));
        assert!(name_matches("SNVS power key", Role::Power));
        assert!(name_matches("30370000.snvs:snvs-powerkey", Role::Power));
        assert!(name_matches("pt_mt", Role::Touch));
        assert!(name_matches("Capacitive TouchScreen", Role::Touch));
        assert!(!name_matches("pt_mt", Role::Power));
        assert!(!name_matches("SNVS power key", Role::Pen));
    }

    #[test]
    fn input_event_matches_linux_word_size() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<InputEvent>(), 24);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(std::mem::size_of::<InputEvent>(), 16);
    }

    #[test]
    fn axis_span_uses_wide_arithmetic() {
        let axis = AxisInfo {
            value: 0,
            minimum: i32::MIN,
            maximum: i32::MAX,
        };
        assert_eq!(axis.span(), u32::MAX as i64);
        assert_eq!(axis.clamp(i32::MIN), i32::MIN);
    }
}
